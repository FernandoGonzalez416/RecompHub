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

/// Resolves a canonical Wikipedia video game title using fuzzy search (`list=search`)
/// when exact page lookup misses due to typos, missing spaces, accents, or abbreviations.
pub async fn resolve_canonical_wiki_title(query: &str) -> Option<String> {
    let client = build_client().ok()?;
    search_wikipedia_canonical_title(&client, query).await
}

async fn search_wikipedia_canonical_title(
    client: &reqwest::Client,
    query: &str,
) -> Option<String> {
    let clean = crate::scanner::normalize_title_spacing(query);
    let q = clean.trim();
    if q.is_empty() {
        return None;
    }

    let search_term = format!("{} video game", q);
    let encoded = urlencoding::encode(&search_term);
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=5&format=json&formatversion=2",
        encoded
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
            || lower_t.contains("(series)")
            || lower_t.contains("(franchise)")
            || lower_t.contains("(disambiguation)")
            || lower_t.contains("characters")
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
            || snippet.contains("video game")
            || snippet.contains("developed by")
            || snippet.contains("published by")
            || snippet.contains("arcade")
            || snippet.contains("playstation")
            || snippet.contains("nintendo")
            || snippet.contains("xbox");
        if !seems_game {
            continue;
        }
        if titles_loosely_match(q, title) {
            return Some(canonical_title(title));
        }
    }

    None
}

/// Checks whether a candidate title is a safe, high-confidence match for a messy query
/// (handles typos, missing spaces, missing colons, and missing accents without grabbing unrelated games).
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

    // High token overlap check (all query tokens present when extra candidate tokens are 4-digit years,
    // e.g. "Cyberpunk" -> "Cyberpunk 2077", otherwise require >= 75% overlap).
    let matched = q_tokens
        .iter()
        .filter(|qt| c_tokens.iter().any(|ct| ct == *qt))
        .count();
    let ratio = (matched * 100) / q_tokens.len().max(c_tokens.len());
    if ratio >= 75 {
        return true;
    }
    matched == q_tokens.len()
        && q_nums.is_empty()
        && c_tokens
            .iter()
            .filter(|ct| !q_tokens.contains(ct))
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

    // Fuzzy rescue pass: if nothing matched yet (typos, glued words, missing accents/colons),
    // ask Wikipedia search for the official game title and retry IMDb + Steam + Wikipedia.
    if results.is_empty() {
        if let Some(canon) = search_wikipedia_canonical_title(&client, lookup_query).await {
            if canon.to_lowercase() != lookup_query.to_lowercase() {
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
/// returning `(saved_path, source, canonical_official_title)`.
pub async fn auto_download_best_cover(
    game_id: &str,
    query: &str,
    steamgriddb_api_key: &str,
    platform: Option<&str>,
    folder_name: &str,
) -> Result<(String, String, Option<String>), String> {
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
                return Ok((path, candidate.source, official));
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
    fn matches_glued_digits_accents_and_roman_numerals() {
        assert!(titles_strictly_match("Metal Slug3", "Metal Slug 3"));
        assert!(titles_strictly_match("MetalSlug3", "Metal Slug 3"));
        assert!(titles_strictly_match("Pokemon Legends Z-A", "Pokémon Legends: Z-A"));
        assert!(titles_strictly_match("Final Fantasy VII", "Final Fantasy 7"));
        assert!(titles_strictly_match("Final Fantasy IX", "Final Fantasy 9"));
        assert!(titles_loosely_match("metalslug3", "Metal Slug 3"));
        assert!(titles_loosely_match("Cyberpunk", "Cyberpunk 2077"));

        // Reject false positives and wrong numbered sequels
        assert!(!titles_strictly_match("Dante's Inferno", "Dantes Bullet Inferno"));
        assert!(!titles_strictly_match("Orbitals", "Orbital Strike VR"));
        assert!(!titles_loosely_match("Metal Slug 3", "Metal Slug 2"));
        assert!(!titles_loosely_match("Dark Souls", "Dark Souls 2"));
    }
}
