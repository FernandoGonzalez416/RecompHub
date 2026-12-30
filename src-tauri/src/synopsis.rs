use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const USER_AGENT: &str = "RecompHub/0.1 (https://github.com/FernandoGonzalez416/RecompHub; Desktop Game Launcher)";

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))
}

async fn get_json_with_retry(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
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

/// Fetches concise, clean video game synopses for many games at once.
/// Primary source: English Wikipedia (`en.wikipedia.org`).
/// Fallback: Spanish Wikipedia (`es.wikipedia.org`).
/// Returns `HashMap<game_id, (synopsis_text, lang_code)>`.
pub async fn batch_lookup_synopses(
    queries: &[(String, String)], // (game_id, query)
) -> HashMap<String, (String, String)> {
    let mut results: HashMap<String, (String, String)> = HashMap::new();
    if queries.is_empty() {
        return results;
    }
    let Ok(client) = build_client() else {
        return results;
    };

    // Pass 1: English Wikipedia
    let en_hits = fetch_batch_for_lang(&client, "en", "video game", queries).await;
    for (id, text) in en_hits {
        results.insert(id, (text, "EN".to_string()));
    }

    // Pass 2: Spanish Wikipedia only for missing games
    let missing: Vec<(String, String)> = queries
        .iter()
        .filter(|(id, _)| !results.contains_key(id))
        .cloned()
        .collect();

    if !missing.is_empty() {
        let es_hits = fetch_batch_for_lang(&client, "es", "videojuego", &missing).await;
        for (id, text) in es_hits {
            results.insert(id, (text, "ES".to_string()));
        }
    }

    // Pass 3: Fuzzy Wikipedia search fallback for games whose folder title had typos,
    // glued digits/words, missing colons, or missing accents.
    let still_missing: Vec<(String, String)> = queries
        .iter()
        .filter(|(id, _)| !results.contains_key(id))
        .cloned()
        .collect();

    for (id, raw_query) in still_missing {
        let clean = crate::scanner::normalize_title_spacing(&raw_query);
        if let Some((text, lang)) = fuzzy_search_synopsis(&client, &clean, "en", "video game").await
        {
            results.insert(id, (text, lang));
            continue;
        }
        if let Some((text, lang)) = fuzzy_search_synopsis(&client, &clean, "es", "videojuego").await
        {
            results.insert(id, (text, lang));
            continue;
        }
        // Final rescue: resolve localized folder names (ES/PT/FR/DE/IT) to their official English title
        if let Some(en_title) = crate::covers::resolve_canonical_wiki_title(&clean).await {
            let single = vec![(id.clone(), en_title.clone())];
            let en_hit = fetch_batch_for_lang(&client, "en", "video game", &single).await;
            if let Some(text) = en_hit.get(&id) {
                results.insert(id, (text.clone(), "EN".to_string()));
                continue;
            }
            if let Some((text, lang)) =
                fuzzy_search_synopsis(&client, &en_title, "en", "video game").await
            {
                results.insert(id, (text, lang));
            }
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }

    results
}

async fn fuzzy_search_synopsis(
    client: &reqwest::Client,
    query: &str,
    lang: &str,
    disambig: &str,
) -> Option<(String, String)> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let search_term = format!("{} {}", q, disambig);
    let encoded = urlencoding::encode(&search_term);
    let url = format!(
        "https://{}.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=4&format=json&formatversion=2",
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
            || lower_t.contains("(series)")
            || lower_t.contains("(franchise)")
            || lower_t.contains("(franquicia)")
            || lower_t.contains("(serie)")
            || lower_t.contains("(saga)")
            || lower_t.contains("disambiguation")
            || lower_t.contains("desambiguación")
        {
            continue;
        }
        if !crate::covers::titles_loosely_match(q, title) {
            continue;
        }

        let single = vec![("hit".to_string(), title.to_string())];
        let hits = fetch_batch_for_lang(client, lang, disambig, &single).await;
        if let Some(text) = hits.get("hit") {
            if looks_like_video_game(text, title, lang) {
                return Some((text.clone(), lang.to_uppercase()));
            }
        }
    }

    None
}

pub async fn fetch_single_synopsis(query: &str) -> Result<(String, String), String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Search title is empty.".to_string());
    }
    let single = vec![("single".to_string(), q.to_string())];
    let map = batch_lookup_synopses(&single).await;
    map.get("single")
        .cloned()
        .ok_or_else(|| format!("No synopsis found for \"{}\".", q))
}

async fn fetch_batch_for_lang(
    client: &reqwest::Client,
    lang: &str,
    disambig: &str,
    queries: &[(String, String)],
) -> HashMap<String, String> {
    let mut results = HashMap::new();

    for chunk in queries.chunks(16) {
        let mut requested_titles: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for (_, query) in chunk {
            let q = query.trim();
            if q.is_empty() {
                continue;
            }
            for variant in [format!("{} ({})", q, disambig), q.to_string()] {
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
            "https://{}.wikipedia.org/w/api.php?action=query&redirects=1&titles={}&prop=extracts&exintro=1&explaintext=1&exsentences=4&format=json&formatversion=2",
            lang, encoded
        );

        let Ok(json) = get_json_with_retry(client, &url).await else {
            continue;
        };

        let page_map = parse_extracts_batch(&json, lang);

        for (game_id, query) in chunk {
            let q = query.trim();
            if q.is_empty() {
                continue;
            }
            let disambig_key = format!("{} ({})", q, disambig).to_lowercase();
            let exact_key = q.to_lowercase();

            let picked = page_map
                .get(&disambig_key)
                .map(|(text, _)| text.clone())
                .or_else(|| {
                    page_map.get(&exact_key).and_then(|(text, title)| {
                        if looks_like_video_game(text, title, lang) {
                            Some(text.clone())
                        } else {
                            None
                        }
                    })
                });

            if let Some(clean) = picked {
                results.insert(game_id.clone(), clean);
            }
        }

        if queries.len() > 16 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    results
}

fn parse_extracts_batch(json: &Value, _lang: &str) -> HashMap<String, (String, String)> {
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

    let mut by_final: HashMap<String, (String, String)> = HashMap::new();
    if let Some(pages) = query_obj.get("pages").and_then(|v| v.as_array()) {
        for page in pages {
            if page.get("missing").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let Some(title) = page.get("title").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(raw_extract) = page.get("extract").and_then(|v| v.as_str()) else {
                continue;
            };
            let cleaned = clean_extract(raw_extract);
            if cleaned.len() >= 35 {
                by_final.insert(title.to_lowercase(), (cleaned, title.to_string()));
            }
        }
    }

    for (k, v) in &by_final {
        map.insert(k.clone(), v.clone());
    }
    for (from, to) in &redirects {
        let target = redirects.get(to).unwrap_or(to);
        if let Some(val) = by_final.get(target) {
            map.insert(from.clone(), val.clone());
        }
    }
    for (from, to) in &normalized {
        let resolved = redirects.get(to).unwrap_or(to);
        let final_target = redirects.get(resolved).unwrap_or(resolved);
        if let Some(val) = by_final.get(final_target) {
            map.insert(from.clone(), val.clone());
        }
    }

    map
}

fn clean_extract(raw: &str) -> String {
    let normalized = raw
        .replace('\u{200b}', "")
        .replace('\u{00a0}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    normalized.trim().to_string()
}

fn looks_like_video_game(text: &str, title: &str, lang: &str) -> bool {
    let lower_t = title.to_lowercase();
    let lower = text.to_lowercase();
    if lower_t.contains("videojuego") || lower_t.contains("video game") {
        return true;
    }
    if lang == "es" {
        [
            "videojuego",
            "juego de acción",
            "juego de aventura",
            "juego de rol",
            "juego de carreras",
            "juego de plataformas",
            "juego de terror",
            "juego de disparos",
            "juego de lucha",
            "nintendo",
            "playstation",
            "xbox",
            "gamecube",
            "dreamcast",
            "desarrollado por",
            "publicado por",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
    } else {
        [
            "video game",
            "action game",
            "adventure game",
            "role-playing game",
            "platform game",
            "fighting game",
            "racing game",
            "shooter game",
            "horror game",
            "nintendo",
            "playstation",
            "xbox",
            "gamecube",
            "dreamcast",
            "developed by",
            "published by",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
    }
}
