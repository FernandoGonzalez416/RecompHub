use crate::models::CoverCandidate;
use crate::storage::{covers_dir, remove_existing_covers_for_id, sanitize_extension};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::fs;

const USER_AGENT: &str = "RecompHub/0.1 (https://github.com/FernandoGonzalez416/RecompHub; Desktop Game Launcher)";

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))
}

/// Performs a GET request returning JSON, with gentle retry/backoff on HTTP 429.
async fn get_json_with_retry(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(Duration::from_millis(350 * (attempt + 1))).await;
                continue;
            }
        };

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let wait_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2)
                .min(8);
            last_err = "HTTP 429 Too Many Requests".to_string();
            tokio::time::sleep(Duration::from_secs(wait_secs)).await;
            continue;
        }

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        return resp.json::<Value>().await.map_err(|e| e.to_string());
    }
    Err(last_err)
}

/// Converts a full-size IMDb/Amazon image URL (`..._V1_.jpg`) into a crisp,
/// lightweight 600px-wide HD poster (`..._V1_QL85_UX600_.jpg`).
fn optimize_imdb_image_url(url: &str) -> (String, String) {
    if url.contains("media-amazon.com") && url.contains("._V1_.") {
        let full = url.replace("._V1_.", "._V1_QL85_UX600_.");
        let thumb = url.replace("._V1_.", "._V1_QL75_UX320_.");
        return (full, thumb);
    }
    (url.to_string(), url.to_string())
}

/// Computes the preferred release-year window from a port's console/platform and folder hints.
/// For example: Switch 2 -> >= 2025, Switch -> 2017..=2025, remake/remaster -> newest edition.
fn score_imdb_candidate(
    year: Option<u64>,
    is_vertical: bool,
    platform: Option<&str>,
    folder_name: &str,
) -> i32 {
    let mut score: i32 = 0;
    let plat = platform.unwrap_or("").to_lowercase();
    let folder = folder_name.to_lowercase();
    let is_remake_hint = folder.contains("remake")
        || folder.contains("remaster")
        || folder.contains("definitive")
        || folder.contains("recompiled");

    if let Some(y) = year {
        let yi = y as i32;
        if plat.contains("switch 2") || plat.contains("sw2") {
            if yi >= 2025 {
                score += 120;
            } else if yi >= 2020 {
                score += 40;
            } else {
                score -= 30;
            }
        } else if plat.contains("switch") && !plat.contains("wii u") {
            if (2017..=2025).contains(&yi) {
                score += 120;
            } else if yi >= 2026 {
                score += 60;
            } else {
                score -= 25;
            }
        } else if plat.contains("wii u") {
            if (2012..=2017).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("3ds") {
            if (2011..=2019).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("ps4") {
            if (2013..=2022).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("ps3") || plat.contains("x360") {
            if (2006..=2014).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("wii") {
            if (2006..=2012).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("gamecube") || plat.contains("gc") || plat.contains("ps2") || plat.contains("xbox") {
            if (2000..=2007).contains(&yi) {
                score += 100;
            }
        } else if plat.contains("n64") || plat.contains("ps1") || plat.contains("dreamcast") {
            if (1995..=2001).contains(&yi) {
                score += 100;
            }
        }

        if is_remake_hint {
            // Strongly favor newer remake/remaster releases when folder explicitly says so
            score += (yi - 1990).clamp(0, 60);
        }
    }

    // Prefer crisp vertical 2:3 posters when editions tie (or have no platform mismatch)
    if is_vertical {
        score += 35;
    }

    score
}

async fn search_imdb_with_client(
    client: &reqwest::Client,
    query: &str,
    hint_year: Option<&str>,
    platform: Option<&str>,
    folder_name: &str,
) -> Vec<CoverCandidate> {
    let spaced_query = crate::scanner::normalize_title_spacing(query);
    let base_clean = spaced_query
        .replace([':', '\'', '’', '™', '®'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let folded_clean = fold_ascii_str(&base_clean);

    let mut attempts: Vec<String> = vec![spaced_query.trim().to_lowercase()];
    let raw_lower = query.trim().to_lowercase();
    if !raw_lower.is_empty() && !attempts.contains(&raw_lower) {
        attempts.push(raw_lower);
    }
    if !base_clean.is_empty() && !attempts.contains(&base_clean) {
        attempts.push(base_clean.clone());
    }
    if !folded_clean.is_empty() && !attempts.contains(&folded_clean) {
        attempts.push(folded_clean);
    }
    if let Some(yr) = hint_year {
        attempts.push(format!("{} {}", base_clean, yr));
    }

    let mut scored: Vec<(i32, CoverCandidate)> = Vec::new();
    let mut seen_urls = HashSet::new();

    for term in attempts {
        if term.is_empty() {
            continue;
        }
        let encoded = urlencoding::encode(&term);
        let url = format!(
            "https://v3.sg.media-imdb.com/suggestion/x/{}.json?includeVideos=0",
            encoded
        );

        let Ok(json) = get_json_with_retry(client, &url).await else {
            continue;
        };

        let Some(items) = json.get("d").and_then(|v| v.as_array()) else {
            continue;
        };

        for item in items {
            let q_kind = item
                .get("qid")
                .or_else(|| item.get("q"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            if !q_kind.contains("videogame") && !q_kind.contains("video game") {
                continue;
            }

            let title = item.get("l").and_then(|v| v.as_str()).unwrap_or("");
            if !titles_strictly_match(query, title) {
                continue;
            }

            let Some(img_obj) = item.get("i") else {
                continue;
            };
            let Some(raw_url) = img_obj.get("imageUrl").and_then(|v| v.as_str()) else {
                continue;
            };

            let w = img_obj.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            let h = img_obj.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            // Treat vertical and near-square box art (h >= 0.9 * w) favorably,
            // while flagging wide banners (e.g. 1600x800) as non-vertical.
            let is_vertical = w > 0 && h > 0 && (h * 100) >= (w * 90);
            let is_wide_banner = w > 0 && h > 0 && (w * 100) >= (h * 135);
            let year = item.get("y").and_then(|v| v.as_u64());

            let (opt_url, thumb_url) = optimize_imdb_image_url(raw_url);
            if seen_urls.insert(opt_url.clone()) {
                let display_title = match year {
                    Some(y) => format!("{} ({})", title, y),
                    None => title.to_string(),
                };
                let mut sc = score_imdb_candidate(year, is_vertical, platform, folder_name);
                if is_wide_banner {
                    sc -= 80;
                }
                scored.push((
                    sc,
                    CoverCandidate {
                        url: opt_url,
                        thumb_url,
                        source: "IMDb".to_string(),
                        title: display_title,
                        is_vertical,
                    },
                ));
            }
        }

        // Stop early only if we found a high-confidence era-matched candidate (or vertical without era hint)
        let has_strong_match = scored.iter().any(|(sc, _)| *sc >= 100);
        if has_strong_match || (platform.is_none() && scored.iter().any(|(_, c)| c.is_vertical)) {
            break;
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, c)| c).collect()
}

/// Fetches the game's release year from Wikipedia intro wikitext when IMDb's
/// default suggestion slots are crowded by a book/movie (e.g. "Dante's Inferno").
async fn fetch_wikipedia_release_year(client: &reqwest::Client, query: &str) -> Option<String> {
    static YEAR_RE: OnceLock<Regex> = OnceLock::new();
    let re = YEAR_RE.get_or_init(|| Regex::new(r"\b(19[7-9]\d|20[0-3]\d)\b").unwrap());

    let title = format!("{} (video game)", query.trim());
    let encoded = urlencoding::encode(&title);
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&redirects=1&titles={}&prop=revisions&rvprop=content&rvslots=main&rvsection=0&format=json&formatversion=2",
        encoded
    );

    let json = get_json_with_retry(client, &url).await.ok()?;
    let page = json
        .get("query")
        .and_then(|q| q.get("pages"))
        .and_then(|p| p.as_array())
        .and_then(|a| a.first())?;
    if page.get("missing").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }

    let content = page
        .get("revisions")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .and_then(|rev| rev.get("slots"))
        .and_then(|s| s.get("main"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())?;

    re.find(content).map(|m| m.as_str().to_string())
}

/// Resolves canonical English Wikipedia video game title(s) using fuzzy search (`list=search`)
/// across English first, then Spanish, Portuguese, French, German, and Italian Wikipedia
/// (using `redirecttitle` + `langlinks=en`) when exact lookup misses due to typos, subtitles,
/// missing spaces, accents, or localized folder names.
pub async fn resolve_canonical_wiki_title(query: &str) -> Option<String> {
    resolve_canonical_wiki_titles(query)
        .await
        .into_iter()
        .next()
}

pub async fn resolve_canonical_wiki_titles(query: &str) -> Vec<String> {
    let Ok(client) = build_client() else {
        return Vec::new();
    };
    search_wikipedia_canonical_titles(&client, query).await
}

async fn search_wikipedia_canonical_titles(
    client: &reqwest::Client,
    query: &str,
) -> Vec<String> {
    let clean = crate::scanner::normalize_title_spacing(query);
    let q = clean.trim();
    if q.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<String> = Vec::new();

    // Pass 1: English Wikipedia fuzzy search
    if let Some(hit) = search_wikipedia_single_lang(client, "en", "video game", q).await {
        out.push(hit);
        return out;
    }

    // Pass 2: Localized Wikipedia editions + `langlinks=en` translation
    for (lang, disambig) in [
        ("es", "videojuego"),
        ("pt", "jogo eletrônico"),
        ("fr", "jeu vidéo"),
        ("de", "Computerspiel"),
        ("it", "videogioco"),
    ] {
        if let Some(local_hit) = search_wikipedia_single_lang(client, lang, disambig, q).await {
            let canon_local = canonical_title(&local_hit);
            if let Some(en_title) = fetch_wikipedia_en_langlink(client, lang, &local_hit).await {
                let canon_en = canonical_title(&en_title);
                if canon_local.len() > canon_en.len()
                    && canon_local
                        .to_lowercase()
                        .starts_with(&canon_en.to_lowercase())
                {
                    out.push(canon_local);
                    out.push(canon_en);
                } else {
                    out.push(canon_en);
                    if !out.iter().any(|x| x.eq_ignore_ascii_case(&canon_local)) {
                        out.push(canon_local);
                    }
                }
            } else {
                out.push(canon_local);
            }
            break;
        }
    }

    out
}

async fn search_wikipedia_single_lang(
    client: &reqwest::Client,
    lang: &str,
    disambig: &str,
    q: &str,
) -> Option<String> {
    let search_term = format!("{} {}", q, disambig);
    let encoded = urlencoding::encode(&search_term);
    let url = format!(
        "https://{}.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srprop=snippet|redirecttitle&srlimit=5&format=json&formatversion=2",
        lang, encoded
    );

    let json = get_json_with_retry(client, &url).await.ok()?;
    let items = json
        .get("query")
        .and_then(|qo| qo.get("search"))
        .and_then(|s| s.as_array())?;

    for item in items {
        let Some(title) = item.get("title").and_then(|v| v.as_str()) else {
            continue;
        };
        let lower_t = title.to_lowercase();
        if lower_t.starts_with("list of ")
            || lower_t.starts_with("anexo:")
            || lower_t.starts_with("liste der ")
            || lower_t.starts_with("liste des ")
            || lower_t.starts_with("lista de ")
            || lower_t.starts_with("lista di ")
            || lower_t.contains("(series)")
            || lower_t.contains("(franchise)")
            || lower_t.contains("(franquicia)")
            || lower_t.contains("(franquia)")
            || lower_t.contains("(serie)")
            || lower_t.contains("(série)")
            || lower_t.contains("(saga)")
            || lower_t.contains("(disambiguation)")
            || lower_t.contains("(desambiguación)")
            || lower_t.contains("(desambiguação)")
            || lower_t.contains("(homonymie)")
            || lower_t.contains("(begriffsklärung)")
            || lower_t.contains("(disambigua)")
            || lower_t.contains("characters")
            || lower_t.contains("personajes")
            || lower_t.contains("soundtrack")
        {
            continue;
        }
        let snippet = item
            .get("snippet")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        let seems_game = lower_t.contains("video game")
            || lower_t.contains("videojuego")
            || lower_t.contains("jogo")
            || lower_t.contains("jeu vidéo")
            || lower_t.contains("computerspiel")
            || lower_t.contains("videogioco")
            || snippet.contains("video game")
            || snippet.contains("videojuego")
            || snippet.contains("jogo eletrônico")
            || snippet.contains("jeu vidéo")
            || snippet.contains("computerspiel")
            || snippet.contains("videogioco")
            || snippet.contains("developed by")
            || snippet.contains("desarrollado por")
            || snippet.contains("desenvolvido por")
            || snippet.contains("développé par")
            || snippet.contains("entwickelt")
            || snippet.contains("sviluppato da")
            || snippet.contains("published by")
            || snippet.contains("publicado por")
            || snippet.contains("édité par")
            || snippet.contains("veröffentlicht")
            || snippet.contains("pubblicato da")
            || snippet.contains("arcade")
            || snippet.contains("playstation")
            || snippet.contains("nintendo")
            || snippet.contains("xbox")
            || snippet.contains("popcap")
            || snippet.contains("tower defense")
            || snippet.contains("defensa de torres");
        if !seems_game {
            continue;
        }

        let redirect_title = item.get("redirecttitle").and_then(|v| v.as_str());
        if titles_loosely_match(q, title)
            || redirect_title
                .map(|rt| titles_loosely_match(q, rt))
                .unwrap_or(false)
        {
            return Some(canonical_title(title));
        }
    }

    None
}

async fn fetch_wikipedia_en_langlink(
    client: &reqwest::Client,
    src_lang: &str,
    title: &str,
) -> Option<String> {
    let encoded = urlencoding::encode(title);
    let url = format!(
        "https://{}.wikipedia.org/w/api.php?action=query&titles={}&prop=langlinks&lllang=en&format=json&formatversion=2",
        src_lang, encoded
    );
    let json = get_json_with_retry(client, &url).await.ok()?;
    json.get("query")
        .and_then(|q| q.get("pages"))
        .and_then(|p| p.as_array())
        .and_then(|a| a.first())
        .and_then(|page| page.get("langlinks"))
        .and_then(|ll| ll.as_array())
        .and_then(|a| a.first())
        .and_then(|item| item.get("title"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Returns true if two normalized words are identical or within edit distance 1 (for words >= 5 chars),
/// catching cross-language cognates and minor typos (e.g. `plantas` ~ `plants`, `zombis` ~ `zombies`,
/// `blodborne` ~ `bloodborne`).
fn tokens_similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let al = a.len();
    let bl = b.len();
    if al < 5 || bl < 5 || al.abs_diff(bl) > 1 {
        return false;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut i = 0;
    let mut j = 0;
    let mut edits = 0;
    while i < ac.len() && j < bc.len() {
        if ac[i] == bc[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if ac.len() > bc.len() {
                i += 1;
            } else if bc.len() > ac.len() {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    if i < ac.len() || j < bc.len() {
        edits += 1;
    }
    edits <= 1
}

/// Checks whether a candidate title is a safe, high-confidence match for a messy query
/// (handles typos, missing spaces, missing colons, subtitles, cross-language cognates,
/// and missing accents without grabbing unrelated games or wrong numbered sequels).
pub fn titles_loosely_match(query: &str, candidate: &str) -> bool {
    let q_tokens = title_tokens(query);
    let c_tokens = title_tokens(candidate);
    if q_tokens.is_empty() || c_tokens.is_empty() {
        return false;
    }
    if q_tokens == c_tokens {
        return true;
    }

    // Compact alphanumeric comparison catches "metalslug3" == "metal slug 3"
    let q_compact = q_tokens.join("");
    let c_compact = c_tokens.join("");
    if q_compact == c_compact {
        return true;
    }

    // Exact sequel/number guard: prevent matching a wrong numbered sequel (e.g. "Metal Slug 3" != "Metal Slug 2",
    // "Dark Souls" != "Dark Souls 2") while still allowing 4-digit years like "Cyberpunk" -> "Cyberpunk 2077".
    let q_nums: Vec<&str> = q_tokens
        .iter()
        .map(String::as_str)
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let c_nums: Vec<&str> = c_tokens
        .iter()
        .map(String::as_str)
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if q_nums != c_nums && (!q_nums.is_empty() || c_nums.iter().any(|n| n.len() <= 2)) {
        return false;
    }

    // Main title before colon match (e.g. "Plantas vs Zombies 2" vs "Plants vs. Zombies 2: It's About Time")
    if !query.contains(':') {
        if let Some((main_part, _)) = candidate.split_once(':') {
            let main_tokens = title_tokens(main_part);
            if !main_tokens.is_empty()
                && main_tokens.len() == q_tokens.len()
                && q_tokens
                    .iter()
                    .zip(main_tokens.iter())
                    .all(|(qt, mt)| tokens_similar(qt, mt))
            {
                return true;
            }
        }
    }

    // High token overlap check (all query tokens present when extra candidate tokens are 4-digit years,
    // e.g. "Cyberpunk" -> "Cyberpunk 2077", otherwise require >= 75% overlap).
    let matched = q_tokens
        .iter()
        .filter(|qt| c_tokens.iter().any(|ct| tokens_similar(qt, ct)))
        .count();
    let ratio = (matched * 100) / q_tokens.len().max(c_tokens.len());
    if ratio >= 75 {
        return true;
    }
    matched == q_tokens.len()
        && q_nums.is_empty()
        && c_tokens
            .iter()
            .filter(|ct| !q_tokens.iter().any(|qt| tokens_similar(qt, ct)))
            .all(|ct| ct.len() == 4 && ct.chars().all(|c| c.is_ascii_digit()))
}

/// Resolves the best IMDb video game poster for a single game, ranking versions by
/// console/era/remake hints (`Switch 2` -> 2025+, `Switch` -> 2017-2025, etc.) and
/// falling back to `<title> <wiki_year>` if the name collides with a movie/book.
pub async fn try_imdb_best_poster(
    query: &str,
    platform: Option<&str>,
    folder_name: &str,
) -> Option<CoverCandidate> {
    let client = build_client().ok()?;
    let normalized = crate::scanner::normalize_title_spacing(query);
    let first = search_imdb_with_client(&client, &normalized, None, platform, folder_name).await;
    if let Some(best) = first.first() {
        return Some(best.clone());
    }

    // Try with Wikipedia's release year to disambiguate (e.g. "Dante's Inferno" -> "2010")
    if let Some(year) = fetch_wikipedia_release_year(&client, &normalized).await {
        let with_year =
            search_imdb_with_client(&client, &normalized, Some(&year), platform, folder_name)
                .await;
        if let Some(best) = with_year.into_iter().next() {
            return Some(best);
        }
    }

    None
}

/// Resolves exact official Wikipedia cover art for MANY games at once in 1-2 batched requests.
pub async fn batch_lookup_wikipedia_covers(
    queries: &[(String, String)], // (game_id, query)
) -> HashMap<String, CoverCandidate> {
    let mut results: HashMap<String, CoverCandidate> = HashMap::new();
    let Ok(client) = build_client() else {
        return results;
    };

    for chunk in queries.chunks(16) {
        let mut requested_titles: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for (_, query) in chunk {
            let q = query.trim();
            if q.is_empty() {
                continue;
            }
            for variant in [format!("{} (video game)", q), q.to_string()] {
                if seen.insert(variant.to_lowercase()) {
                    requested_titles.push(variant);
                }
            }
        }
        if requested_titles.is_empty() {
            continue;
        }

        let joined = requested_titles.join("|");
        let encoded = urlencoding::encode(&joined);
        let url = format!(
            "https://en.wikipedia.org/w/api.php?action=query&redirects=1&titles={}&prop=pageimages&pilicense=any&piprop=original|thumbnail&pithumbsize=600&format=json&formatversion=2",
            encoded
        );

        let Ok(json) = get_json_with_retry(&client, &url).await else {
            continue;
        };

        let page_map = parse_wikipedia_batch_response(&json);

        for (game_id, query) in chunk {
            let q = query.trim();
            if q.is_empty() {
                continue;
            }
            let vg_key = format!("{} (video game)", q).to_lowercase();
            let exact_key = q.to_lowercase();

            let picked = page_map
                .get(&vg_key)
                .or_else(|| page_map.get(&exact_key))
                .cloned();

            if let Some(candidate) = picked {
                results.insert(game_id.clone(), candidate);
            }
        }

        if queries.len() > 16 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    results
}

fn parse_wikipedia_batch_response(json: &Value) -> HashMap<String, CoverCandidate> {
    let mut map = HashMap::new();
    let Some(query_obj) = json.get("query") else {
        return map;
    };

    let mut normalized: HashMap<String, String> = HashMap::new();
    if let Some(arr) = query_obj.get("normalized").and_then(|v| v.as_array()) {
        for item in arr {
            if let (Some(from), Some(to)) = (
                item.get("from").and_then(|v| v.as_str()),
                item.get("to").and_then(|v| v.as_str()),
            ) {
                normalized.insert(from.to_lowercase(), to.to_lowercase());
            }
        }
    }

    let mut redirects: HashMap<String, String> = HashMap::new();
    if let Some(arr) = query_obj.get("redirects").and_then(|v| v.as_array()) {
        for item in arr {
            if let (Some(from), Some(to)) = (
                item.get("from").and_then(|v| v.as_str()),
                item.get("to").and_then(|v| v.as_str()),
            ) {
                redirects.insert(from.to_lowercase(), to.to_lowercase());
            }
        }
    }

    let mut by_final_title: HashMap<String, CoverCandidate> = HashMap::new();
    if let Some(pages) = query_obj.get("pages").and_then(|v| v.as_array()) {
        for page in pages {
            if page.get("missing").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let Some(title) = page.get("title").and_then(|v| v.as_str()) else {
                continue;
            };
            if let Some(cand) = extract_pageimage_candidate(page, title) {
                by_final_title.insert(title.to_lowercase(), cand);
            }
        }
    }

    for (k, v) in &by_final_title {
        map.insert(k.clone(), v.clone());
    }
    for (from, to) in &redirects {
        let target = redirects.get(to).unwrap_or(to);
        if let Some(cand) = by_final_title.get(target) {
            map.insert(from.clone(), cand.clone());
        }
    }
    for (from, to) in &normalized {
        let resolved = redirects.get(to).unwrap_or(to);
        let final_target = redirects.get(resolved).unwrap_or(resolved);
        if let Some(cand) = by_final_title.get(final_target) {
            map.insert(from.clone(), cand.clone());
        }
    }

    map
}

fn extract_pageimage_candidate(page: &Value, title: &str) -> Option<CoverCandidate> {
    let orig_obj = page.get("original");
    let thumb_obj = page.get("thumbnail");

    let raw_url = orig_obj
        .and_then(|o| o.get("source"))
        .and_then(|v| v.as_str())
        .or_else(|| thumb_obj.and_then(|t| t.get("source")).and_then(|v| v.as_str()))?;

    let clean_url = strip_utm(raw_url);
    let lower_url = clean_url.to_lowercase();

    if lower_url.contains(".svg")
        || lower_url.contains("commons-logo")
        || lower_url.contains("symbol")
        || lower_url.contains("disambig")
        || lower_url.contains("question_book")
        || lower_url.contains("ambox")
    {
        return None;
    }

    let thumb_url = thumb_obj
        .and_then(|t| t.get("source"))
        .and_then(|v| v.as_str())
        .map(strip_utm)
        .unwrap_or_else(|| clean_url.clone());

    let dims_obj = orig_obj.or(thumb_obj);
    let w = dims_obj
        .and_then(|d| d.get("width"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let h = dims_obj
        .and_then(|d| d.get("height"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    if (w > 0 && w < 120) || (h > 0 && h < 120) {
        return None;
    }

    let is_vertical = w > 0 && h > 0 && (h * 100) >= (w * 90);

    Some(CoverCandidate {
        url: clean_url,
        thumb_url,
        source: "Wikipedia".to_string(),
        title: title.to_string(),
        is_vertical,
    })
}

fn strip_utm(url: &str) -> String {
    if let Some((base, query)) = url.split_once('?') {
        if query.starts_with("utm_") {
            return base.to_string();
        }
    }
    url.to_string()
}

/// Searches for cover art candidates across:
/// 1. SteamGridDB (if API key provided — best vertical 600x900 HD grids)
/// 2. IMDb (no key — crisp vertical 2:3 official game posters with zero plastic case borders!)
/// 3. Steam Store (no key — strict title match only, `library_600x900.jpg`)
/// 4. Wikipedia (`pilicense=any` official box art fallback)
pub async fn search_covers(
    query: &str,
    steamgriddb_api_key: &str,
    platform: Option<&str>,
    folder_name: &str,
) -> Result<Vec<CoverCandidate>, String> {
    let clean_query = query.trim();
    if clean_query.is_empty() {
        return Ok(Vec::new());
    }

    let client = build_client()?;
    let mut results: Vec<CoverCandidate> = Vec::new();

    if !steamgriddb_api_key.trim().is_empty() {
        if let Ok(sgdb) = search_steamgriddb(&client, clean_query, steamgriddb_api_key.trim()).await
        {
            results.extend(sgdb);
        }
    }

    // Run IMDb, Steam Store, and Wikipedia search concurrently!
    let normalized_query = crate::scanner::normalize_title_spacing(clean_query);
    let expanded_query = crate::scanner::expand_franchise_prefix(&normalized_query);
    let lookup_query = expanded_query.as_str();
    let single_query = vec![("single".to_string(), lookup_query.to_string())];
    let (imdb_res, steam_res, wiki_exact) = tokio::join!(
        search_imdb_with_client(&client, lookup_query, None, platform, folder_name),
        search_steam_store(&client, lookup_query),
        batch_lookup_wikipedia_covers(&single_query)
    );

    results.extend(imdb_res);

    // If IMDb missed (e.g. Dante's Inferno), retry with Wikipedia release year
    if !results.iter().any(|c| c.source == "IMDb") {
        if let Some(year) = fetch_wikipedia_release_year(&client, lookup_query).await {
            let extra = search_imdb_with_client(&client, lookup_query, Some(&year), platform, folder_name).await;
            results.extend(extra);
        }
    }

    if let Ok(mut items) = steam_res {
        results.append(&mut items);
    }
    if let Some(exact_cand) = wiki_exact.get("single") {
        results.push(exact_cand.clone());
    }

    // Fuzzy rescue pass: if nothing matched yet (typos, glued words, subtitles, missing accents,
    // or non-English folder names like "Plantas vs Zombies 2"), ask English/Spanish Wikipedia
    // for canonical title(s) and retry IMDb + Steam + Wikipedia.
    if results.is_empty() {
        for canon in search_wikipedia_canonical_titles(&client, lookup_query).await {
            if canon.to_lowercase() == lookup_query.to_lowercase() {
                continue;
            }
            let canon_single = vec![("single".to_string(), canon.clone())];
            let (imdb_fb, steam_fb, wiki_fb) = tokio::join!(
                search_imdb_with_client(&client, &canon, None, platform, folder_name),
                search_steam_store(&client, &canon),
                batch_lookup_wikipedia_covers(&canon_single)
            );
            results.extend(imdb_fb);
            if let Ok(mut items) = steam_fb {
                results.append(&mut items);
            }
            if let Some(cand) = wiki_fb.get("single") {
                results.push(cand.clone());
            }
            if !results.is_empty() {
                break;
            }
        }
    }

    let mut seen = HashSet::new();
    results.retain(|c| seen.insert(c.url.clone()));

    Ok(results)
}

/// Strips trailing `(2024)` / `(video game)` qualifiers from a matched cover candidate
/// to produce a clean canonical display title (e.g. `"The Legend of Zelda: Echoes of Wisdom"`).
pub fn canonical_title(raw: &str) -> String {
    static QUAL_RE: OnceLock<Regex> = OnceLock::new();
    let re = QUAL_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*\((?:\d{4}|video game|videojuego)\)\s*$").unwrap()
    });
    re.replace(raw.trim(), "").trim().to_string()
}

/// Automatically downloads the single best cover art for a game into disk cache,
/// returning `(saved_path, source, canonical_official_title, remote_url)`.
pub async fn auto_download_best_cover(
    game_id: &str,
    query: &str,
    steamgriddb_api_key: &str,
    platform: Option<&str>,
    folder_name: &str,
) -> Result<(String, String, Option<String>, String), String> {
    let candidates = search_covers(query, steamgriddb_api_key, platform, folder_name).await?;
    if candidates.is_empty() {
        return Err(format!("No cover art found for \"{}\".", query));
    }

    // Prefer crisp vertical/square box art over very wide banners (e.g. 1600x800 IMDb banners)
    let mut ranked = candidates;
    ranked.sort_by_key(|c| match (c.source.as_str(), c.is_vertical) {
        ("SteamGridDB", true) => 0,
        ("IMDb", true) => 1,
        ("Steam", true) => 2,
        ("Wikipedia", true) => 3,
        ("Wikipedia", false) => 4,
        ("IMDb", false) => 5,
        ("SteamGridDB", false) => 6,
        ("Steam", false) => 7,
        _ => 8,
    });

    let mut last_err = String::new();
    for candidate in ranked.into_iter().take(4) {
        match download_cover_to_disk(game_id, &candidate.url).await {
            Ok(path) => {
                let official = if matches!(candidate.source.as_str(), "IMDb" | "Wikipedia") {
                    let c = canonical_title(&candidate.title);
                    if c.len() >= 2 { Some(c) } else { None }
                } else {
                    None
                };
                return Ok((path, candidate.source, official, candidate.url));
            }
            Err(e) => last_err = e,
        }
    }

    Err(if last_err.is_empty() {
        "Could not download any cover art.".to_string()
    } else {
        last_err
    })
}

/// Returns true if a URL is a genuine native 1:1 store/icon asset (not a cropped poster).
pub fn is_native_discord_square_url(url: &str) -> bool {
    let lower = url.trim().to_lowercase();
    lower.contains("nintendo.com/eu/media/images")
        || lower.contains("vulcan.dl.playstation.net")
        || lower.contains("apollo2.dl.playstation.net")
        || lower.contains("store-images.s-microsoft.com")
        || lower.contains("mzstatic.com")
        || lower.contains("steamgriddb.com")
        || lower.contains("cdn.discordapp.com/app-icons")
}

/// Non-destructive fallback for IMDb/Amazon image URLs when no native 1:1 store tile exists:
/// uses `FMpng_SS512_.png` (transparent PNG padding inside 512x512 — zero white bars on
/// Discord's dark UI, and zero cropping of faces or logos).
pub fn to_discord_square_url(url: &str) -> String {
    static IMDB_VER_RE: OnceLock<Regex> = OnceLock::new();
    let trimmed = url.trim();
    if trimmed.contains("media-amazon.com") && trimmed.contains("._V1_") {
        let re = IMDB_VER_RE.get_or_init(|| Regex::new(r"\._V1_[^/]*\.[a-zA-Z0-9]+$").unwrap());
        return re.replace(trimmed, "._V1_QL85_FMpng_SS512_.png").to_string();
    }
    trimmed.to_string()
}

/// Searches official storefronts for a genuine, natively composed 1:1 square image
/// specifically for Discord Rich Presence, leaving the library's 2:3 cover untouched.
///
/// Priority:
/// 1. SteamGridDB 512x512/1024x1024 square grid (if API key configured)
/// 2. Official console storefront matching the port's platform hint:
///    - Nintendo eShop EU (`image_url_sq_s`, 500x500 native 1:1)
///    - PlayStation Store (`vulcan`/`apollo2`, up to 1024x1024 native 1:1)
///    - Xbox / Microsoft Store (`store-images.s-microsoft.com`, 512x512 native 1:1)
///    - Apple App Store / iTunes (`artworkUrl512`, 512x512 native 1:1)
/// 3. Remaining official storefronts (for multiplatform ports & PC games)
/// 4. Non-destructive `SS512` fallback from the existing remote cover URL
pub async fn resolve_discord_cover_url(
    query: &str,
    steamgriddb_api_key: &str,
    platform: Option<&str>,
    folder_name: &str,
    existing_cover_url: Option<&str>,
) -> Option<String> {
    let client = build_client().ok()?;
    let normalized = crate::scanner::normalize_title_spacing(query);
    let expanded = crate::scanner::expand_franchise_prefix(&normalized);
    let q = expanded.trim();
    let plat = platform.unwrap_or("").to_lowercase();

    if !steamgriddb_api_key.trim().is_empty() {
        if let Some(sq) =
            search_steamgriddb_square(&client, q, steamgriddb_api_key.trim()).await
        {
            return Some(sq);
        }
    }

    // Order official 1:1 storefronts by the game's platform hint so exclusives hit on the first call
    // and multiplatform games get the cleanest icon for their original console.
    let mut order: Vec<&str> = if plat.contains("switch")
        || plat.contains("wii")
        || plat.contains("3ds")
        || plat.contains("gamecube")
        || plat.contains("gc")
        || plat.contains("n64")
        || plat.contains("nintendo")
    {
        vec!["nintendo", "xbox", "ps", "itunes"]
    } else if plat.contains("ps4") || plat.contains("ps3") || plat.contains("ps2") || plat.contains("ps1") || plat.contains("vita") {
        vec!["ps", "xbox", "nintendo", "itunes"]
    } else if plat.contains("xbox") || plat.contains("x360") {
        vec!["xbox", "ps", "nintendo", "itunes"]
    } else {
        vec!["itunes", "xbox", "nintendo", "ps"]
    };
    let _ = folder_name;

    // Also try querying with the English canonical title if the first pass misses (localized folder names)
    let mut query_attempts = vec![q.to_string()];
    for src in order.drain(..) {
        let hit = query_square_store(&client, src, q, &plat).await;
        if let Some(url) = hit {
            return Some(url);
        }
    }

    if let Some(canon) = search_wikipedia_canonical_titles(&client, q)
        .await
        .into_iter()
        .next()
    {
        if !canon.eq_ignore_ascii_case(q) {
            query_attempts.push(canon);
        }
    }
    if query_attempts.len() > 1 {
        let canon = &query_attempts[1];
        for src in ["nintendo", "ps", "xbox", "itunes"] {
            if let Some(url) = query_square_store(&client, src, canon, &plat).await {
                return Some(url);
            }
        }
    }

    existing_cover_url
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .map(to_discord_square_url)
}

async fn query_square_store(
    client: &reqwest::Client,
    store: &str,
    query: &str,
    plat_lower: &str,
) -> Option<String> {
    match store {
        "nintendo" => search_nintendo_eu_square(client, query, plat_lower).await,
        "ps" => search_playstation_store_square(client, query, plat_lower).await,
        "xbox" => search_xbox_store_square(client, query).await,
        "itunes" => search_itunes_square(client, query).await,
        _ => None,
    }
}

/// Nintendo eShop EU public search API — returns official 500x500 1:1 square artwork
/// (`SQ_` / `1x1_`) across Switch 2, Switch, Wii U, 3DS, Wii, GameCube, and N64.
async fn search_nintendo_eu_square(
    client: &reqwest::Client,
    query: &str,
    plat_lower: &str,
) -> Option<String> {
    let encoded = urlencoding::encode(query);
    let url = format!(
        "https://searching.nintendo-europe.com/en/select?q={}&wt=json&rows=8&fq=type:GAME",
        encoded
    );
    let json = get_json_with_retry(client, &url).await.ok()?;
    let docs = json
        .get("response")
        .and_then(|r| r.get("docs"))
        .and_then(|d| d.as_array())?;

    let mut best: Option<(i32, String)> = None;
    for doc in docs {
        let Some(title) = doc.get("title").and_then(|v| v.as_str()) else {
            continue;
        };
        let lower_t = title.to_lowercase();
        if lower_t.contains("soundtrack")
            || lower_t.contains("demo")
            || lower_t.contains("dlc")
            || lower_t.contains("upgrade pack")
        {
            continue;
        }
        let Some(sq_url) = doc
            .get("image_url_sq_s")
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("https://"))
        else {
            continue;
        };

        let strict = titles_strictly_match(query, title);
        let loose = !strict && titles_loosely_match(query, title);
        if !strict && !loose {
            continue;
        }

        let mut score: i32 = if strict { 100 } else { 60 };
        let sq_lower = sq_url.to_lowercase();
        if plat_lower.contains("switch 2") {
            if sq_lower.contains("switch_2") || sq_lower.contains("nswitch2") {
                score += 60;
            }
        } else if plat_lower.contains("switch") && !plat_lower.contains("wii u") {
            if sq_lower.contains("nswitch_") && !sq_lower.contains("nswitch2") {
                score += 60;
            }
        } else if plat_lower.contains("wii u") && sq_lower.contains("wiiu") {
            score += 60;
        } else if plat_lower.contains("3ds") && sq_lower.contains("3ds") {
            score += 60;
        } else if plat_lower.contains("n64") && sq_lower.contains("n64") {
            score += 60;
        }
        // Prefer standard edition over bundled "Nintendo Switch 2 Edition" when platform isn't Switch 2
        if !plat_lower.contains("switch 2") && lower_t.contains("switch 2 edition") {
            score -= 25;
        }

        if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
            best = Some((score, sq_url.to_string()));
        }
    }

    best.map(|(_, u)| u)
}

/// PlayStation Store public Chihiro search API — returns official up to 1024x1024 1:1 square art.
async fn search_playstation_store_square(
    client: &reqwest::Client,
    query: &str,
    plat_lower: &str,
) -> Option<String> {
    let encoded = urlencoding::encode(query);
    let url = format!(
        "https://store.playstation.com/store/api/chihiro/00_09_000/tumbler/US/en/999/{}?size=20&start=0&game_content_type=games",
        encoded
    );
    let json = get_json_with_retry(client, &url).await.ok()?;
    let links = json.get("links").and_then(|v| v.as_array())?;

    let mut best: Option<(i32, String)> = None;
    for item in links {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let content_type = item
            .get("game_contentType")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        if content_type.contains("soundtrack")
            || content_type.contains("costume")
            || content_type.contains("avatar")
            || content_type.contains("theme")
            || content_type.contains("add-on")
        {
            continue;
        }
        let lower_n = name.to_lowercase();
        if lower_n.contains("soundtrack")
            || lower_n.contains("psp")
            || lower_n.contains("demo")
            || lower_n.contains("dlc")
            || lower_n.contains("costume")
        {
            continue;
        }
        let Some(img_url) = item
            .get("images")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|img| img.get("url"))
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("https://"))
        else {
            continue;
        };

        let strict = titles_strictly_match(query, name);
        if !strict {
            continue;
        }

        let mut score: i32 = 100;
        // Strongly prefer crisp 1024x1024 vulcan assets over legacy 240x240 apollo2 PS3/Vita icons
        if img_url.contains("vulcan.dl.playstation.net") {
            score += 80;
        } else if img_url.contains("apollo2.dl.playstation.net") {
            score += 10;
        }
        if content_type == "full game" {
            score += 25;
        }
        if (plat_lower.contains("ps4") || plat_lower.contains("remaster"))
            && lower_n.contains("remastered")
        {
            score += 30;
        }

        if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
            best = Some((score, img_url.to_string()));
        }
    }

    best.map(|(_, u)| u)
}

/// Microsoft / Xbox Store public autosuggest API — returns official 512x512 1:1 square tiles.
async fn search_xbox_store_square(client: &reqwest::Client, query: &str) -> Option<String> {
    let encoded = urlencoding::encode(query);
    let url = format!(
        "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest?market=US&languages=en-US&productFamilyNames=Games&query={}",
        encoded
    );
    let json = get_json_with_retry(client, &url).await.ok()?;
    let groups = json.get("Results").and_then(|v| v.as_array())?;

    for group in groups {
        let Some(products) = group.get("Products").and_then(|v| v.as_array()) else {
            continue;
        };
        for prod in products {
            let Some(title) = prod.get("Title").and_then(|v| v.as_str()) else {
                continue;
            };
            if !titles_strictly_match(query, title) {
                continue;
            }
            let Some(raw_icon) = prod.get("Icon").and_then(|v| v.as_str()) else {
                continue;
            };
            if raw_icon.is_empty() {
                continue;
            }
            let full = if raw_icon.starts_with("//") {
                format!("https:{}?w=512&h=512", raw_icon)
            } else if raw_icon.starts_with("https://") {
                format!("{}?w=512&h=512", raw_icon)
            } else {
                continue;
            };
            return Some(full);
        }
    }

    None
}

/// Apple App Store / iTunes Search API — returns official 512x512 1:1 square icons
/// (great for mobile/multiplatform ports like Plants vs. Zombies 2, Metal Slug X/3, etc.).
async fn search_itunes_square(client: &reqwest::Client, query: &str) -> Option<String> {
    let encoded = urlencoding::encode(query);
    let url = format!(
        "https://itunes.apple.com/search?term={}&entity=software&limit=6",
        encoded
    );
    let json = get_json_with_retry(client, &url).await.ok()?;
    let items = json.get("results").and_then(|v| v.as_array())?;

    for item in items {
        let Some(name) = item.get("trackName").and_then(|v| v.as_str()) else {
            continue;
        };
        let genre = item
            .get("primaryGenreName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        if !genre.is_empty() && !genre.contains("game") {
            continue;
        }
        let lower_n = name.to_lowercase();
        if lower_n.contains("guide")
            || lower_n.contains("wiki")
            || lower_n.contains("companion")
            || lower_n.contains("wallpaper")
        {
            continue;
        }
        if !titles_strictly_match(query, name) && !titles_loosely_match(query, name) {
            continue;
        }
        let art = item
            .get("artworkUrl512")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("artworkUrl100").and_then(|v| v.as_str()))?;
        if art.starts_with("https://") {
            return Some(art.replace("100x100bb", "512x512bb"));
        }
    }

    None
}

async fn search_steamgriddb_square(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Option<String> {
    let encoded = urlencoding::encode(query);
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        encoded
    );
    let search_json: Value = client
        .get(&search_url)
        .bearer_auth(api_key)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let sgdb_id = search_json
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("id"))
        .and_then(|v| v.as_u64())?;

    let grids_url = format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=512x512,1024x1024&types=static",
        sgdb_id
    );
    let grids_json: Value = client
        .get(&grids_url)
        .bearer_auth(api_key)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;

    grids_json
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Resolves the best remote HTTPS cover URL for a game without touching disk
/// (used to backfill Discord Rich Presence images for previously cached games).
pub async fn resolve_best_cover_url(
    query: &str,
    steamgriddb_api_key: &str,
    platform: Option<&str>,
    folder_name: &str,
) -> Option<String> {
    let candidates = search_covers(query, steamgriddb_api_key, platform, folder_name)
        .await
        .ok()?;
    let mut ranked = candidates;
    ranked.sort_by_key(|c| match (c.source.as_str(), c.is_vertical) {
        ("SteamGridDB", true) => 0,
        ("IMDb", true) => 1,
        ("Steam", true) => 2,
        ("Wikipedia", true) => 3,
        ("Wikipedia", false) => 4,
        ("IMDb", false) => 5,
        ("SteamGridDB", false) => 6,
        ("Steam", false) => 7,
        _ => 8,
    });
    ranked
        .into_iter()
        .find(|c| c.url.starts_with("https://") || c.url.starts_with("http://"))
        .map(|c| c.url)
}

pub async fn download_cover_to_disk(game_id: &str, url: &str) -> Result<String, String> {
    let client = build_client()?;
    let mut last_err = String::new();

    for attempt in 0..3 {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Error downloading image: {}", e);
                tokio::time::sleep(Duration::from_millis(450 * (attempt + 1))).await;
                continue;
            }
        };

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let wait_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2)
                .min(8);
            last_err = "HTTP 429 while downloading cover art".to_string();
            tokio::time::sleep(Duration::from_secs(wait_secs)).await;
            continue;
        }

        if !resp.status().is_success() {
            return Err(format!("HTTP {} while downloading cover art", resp.status()));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        if let Some(ct) = content_type.as_deref() {
            if !ct.starts_with("image/") && !ct.contains("octet-stream") {
                return Err("The URL did not return a valid image.".to_string());
            }
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Error reading image bytes: {}", e))?;

        if bytes.len() < 1024 {
            return Err("Downloaded image is too small.".to_string());
        }

        let ext = sanitize_extension(url, content_type.as_deref());
        remove_existing_covers_for_id(game_id);

        let stamp = chrono::Utc::now().timestamp_millis();
        let dest = covers_dir().join(format!("{}.{}.{}", game_id, stamp, ext));
        fs::write(&dest, &bytes)
            .await
            .map_err(|e| format!("Error saving cover to disk: {}", e))?;

        return Ok(dest.to_string_lossy().to_string());
    }

    Err(if last_err.is_empty() {
        "Could not download the image.".to_string()
    } else {
        last_err
    })
}

pub async fn try_steamgriddb_best(query: &str, api_key: &str) -> Option<CoverCandidate> {
    if api_key.trim().is_empty() {
        return None;
    }
    let client = build_client().ok()?;
    let items = search_steamgriddb(&client, query, api_key.trim()).await.ok()?;
    items.into_iter().next()
}

pub async fn try_steam_vertical_best(query: &str) -> Option<CoverCandidate> {
    let client = build_client().ok()?;
    let items = search_steam_store(&client, query).await.ok()?;
    items.into_iter().find(|c| c.is_vertical)
}

async fn search_steamgriddb(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<CoverCandidate>, String> {
    let encoded = urlencoding::encode(query);
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        encoded
    );

    let search_json: Value = client
        .get(&search_url)
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let first = search_json
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| "No results in SteamGridDB".to_string())?;

    let sgdb_id = first
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "Invalid ID".to_string())?;
    let game_name = first
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(query)
        .to_string();

    let grids_url = format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900,342x482&types=static",
        sgdb_id
    );
    let grids_json: Value = client
        .get(&grids_url)
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    if let Some(arr) = grids_json.get("data").and_then(|d| d.as_array()) {
        for item in arr.iter().take(6) {
            if let Some(url) = item.get("url").and_then(|v| v.as_str()) {
                let thumb = item
                    .get("thumb")
                    .and_then(|v| v.as_str())
                    .unwrap_or(url)
                    .to_string();
                out.push(CoverCandidate {
                    url: url.to_string(),
                    thumb_url: thumb,
                    source: "SteamGridDB".to_string(),
                    title: game_name.clone(),
                    is_vertical: true,
                });
            }
        }
    }

    Ok(out)
}

async fn search_steam_store(
    client: &reqwest::Client,
    query: &str,
) -> Result<Vec<CoverCandidate>, String> {
    let encoded = urlencoding::encode(query);
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        encoded
    );

    let json: Value = get_json_with_retry(client, &url).await?;
    let items = match json.get("items").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return Ok(Vec::new()),
    };

    let mut out = Vec::new();

    for item in items.iter().take(5) {
        let id = match item.get("id").and_then(|v| v.as_u64()) {
            Some(i) => i,
            None => continue,
        };
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // EXACT normalized match only so "Dante's Inferno" NEVER matches "Dantes Bullet Inferno"!
        if !titles_strictly_match(query, &name) {
            continue;
        }

        let vertical_url = format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
            id
        );
        if let Ok(head) = client.head(&vertical_url).send().await {
            if head.status().is_success() {
                out.push(CoverCandidate {
                    url: vertical_url.clone(),
                    thumb_url: vertical_url,
                    source: "Steam".to_string(),
                    title: name.clone(),
                    is_vertical: true,
                });
                continue;
            }
        }
    }

    Ok(out)
}

fn fold_ascii_char(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' | 'Ā' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'É' | 'È' | 'Ê' | 'Ë' | 'Ē' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'Í' | 'Ì' | 'Î' | 'Ï' | 'Ī' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ō' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ō' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ū' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        _ => c,
    }
}

fn fold_ascii_str(s: &str) -> String {
    s.chars().map(fold_ascii_char).collect()
}

/// Normalizes a game title into alphanumeric tokens while preserving sequel digits,
/// folding accents, splitting glued digits, expanding common franchise prefixes,
/// and normalizing Roman numerals (`II` -> `2` .. `XII` -> `12`).
fn title_tokens(s: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(ch),
            _ => {}
        }
    }

    let spaced = crate::scanner::normalize_title_spacing(cleaned.trim());
    let expanded = crate::scanner::expand_franchise_prefix(&spaced);
    let stripped = expanded
        .replace(['\'', '’', '™', '®'], "")
        .replace('&', " and ")
        .chars()
        .map(|c| {
            let fc = fold_ascii_char(c);
            if fc.is_alphanumeric() {
                fc.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>();

    stripped
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "the"
                    | "of"
                    | "and"
                    | "a"
                    | "an"
                    | "edition"
                    | "remastered"
                    | "definitive"
                    | "deluxe"
                    | "hd"
                    | "pc"
            )
        })
        .map(|w| match w {
            "ii" => "2".to_string(),
            "iii" => "3".to_string(),
            "iv" => "4".to_string(),
            "v" => "5".to_string(),
            "vi" => "6".to_string(),
            "vii" => "7".to_string(),
            "viii" => "8".to_string(),
            "ix" => "9".to_string(),
            "x" => "10".to_string(),
            "xi" => "11".to_string(),
            "xii" => "12".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// EXACT normalized title match (no extra unrelated words like "Bullet", "Strike", "VR").
/// This eliminates false positives like "Dantes Bullet Inferno" and "Orbital Strike VR".
fn titles_strictly_match(query: &str, candidate: &str) -> bool {
    let q_tokens = title_tokens(query);
    let c_tokens = title_tokens(candidate);
    if q_tokens.is_empty() || c_tokens.is_empty() {
        return false;
    }
    q_tokens == c_tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_imdb_url_to_square_discord_crop() {
        let poster = "https://m.media-amazon.com/images/M/MV5BM2QxNjZlYTEtOWVkNC00OGUxLTgwNjMtN2Y4Y2ZjMzcwZjIxXkEyXkFqcGc@._V1_QL85_UX600_.jpg";
        assert_eq!(
            to_discord_square_url(poster),
            "https://m.media-amazon.com/images/M/MV5BM2QxNjZlYTEtOWVkNC00OGUxLTgwNjMtN2Y4Y2ZjMzcwZjIxXkEyXkFqcGc@._V1_QL85_FMpng_SS512_.png"
        );

        assert!(is_native_discord_square_url(
            "https://vulcan.dl.playstation.net/img/rnd/202011/0711/p8JCvA8692BICXAPoyylh7ed.png"
        ));
        assert!(is_native_discord_square_url(
            "https://www.nintendo.com/eu/media/images/assets/nintendo_switch_2_games/mariokartworld/1x1_NSwitch2_MarioKartWorld_image500w.jpg"
        ));
        assert!(!is_native_discord_square_url(poster));

        let steam = "https://cdn.cloudflare.steamstatic.com/steam/apps/12345/library_600x900.jpg";
        assert_eq!(to_discord_square_url(steam), steam);
    }

    #[test]
    fn matches_glued_digits_accents_and_roman_numerals() {
        assert!(titles_strictly_match("Metal Slug3", "Metal Slug 3"));
        assert!(titles_strictly_match("MetalSlug3", "Metal Slug 3"));
        assert!(titles_strictly_match("Pokemon Legends Z-A", "Pokémon Legends: Z-A"));
        assert!(titles_strictly_match("Final Fantasy VII", "Final Fantasy 7"));
        assert!(titles_strictly_match("Final Fantasy IX", "Final Fantasy 9"));
        assert!(titles_loosely_match("metalslug3", "Metal Slug 3"));
        assert!(titles_loosely_match("Cyberpunk", "Cyberpunk 2077"));
        assert!(titles_loosely_match("Plantas vs Zombies 2", "Plants vs. Zombies 2: It's About Time"));
        assert!(titles_loosely_match("Plants vs Zombies 2", "Plants vs. Zombies 2: It's About Time"));

        // Reject false positives and wrong numbered sequels
        assert!(!titles_strictly_match("Dante's Inferno", "Dantes Bullet Inferno"));
        assert!(!titles_strictly_match("Orbitals", "Orbital Strike VR"));
        assert!(!titles_loosely_match("Metal Slug 3", "Metal Slug 2"));
        assert!(!titles_loosely_match("Dark Souls", "Dark Souls 2"));
        assert!(!titles_loosely_match("Plantas vs Zombies 2", "Plants vs. Zombies"));
    }
}
