use crate::{ai, inventory, repository, Session};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    time::Duration,
};
use tauri::State;

mod hints;
pub mod lookup;
pub mod reconcile;
mod trees;
pub mod updates;
use lookup::{Lookup, SearchError};

static SEARCH_GATE: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

pub(crate) const CACHE: &str = "repositories.json";
type Cache = BTreeMap<String, String>;

pub fn apply_cached_repositories(skills: &mut [inventory::Skill]) {
    let Ok(cache) = ai::data_dir().and_then(|dir| ai::read_json::<Cache>(&dir, CACHE)) else {
        return;
    };
    for skill in skills.iter_mut().filter(|s| s.repository.is_none()) {
        skill.repository = cache
            .get(&skill.digest)
            .and_then(|url| repository::github_url(url));
    }
}

#[derive(Deserialize)]
struct SearchResults {
    items: Vec<Candidate>,
}

#[derive(Deserialize)]
struct Candidate {
    full_name: String,
    default_branch: String,
    fork: bool,
}

#[derive(Deserialize)]
struct SkillIndex {
    skills: Vec<IndexedSkill>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexedSkill {
    skill_id: String,
    source: String,
    installs: u64,
}

fn normalized(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .trim()
        .replace("\r\n", "\n")
}

fn substantial_lines(body: &str) -> HashSet<&str> {
    body.lines()
        .map(str::trim)
        .filter(|line| line.len() >= 32 && !line.starts_with('#'))
        .collect()
}

fn matches_version(expected: &str, remote: &str) -> bool {
    if normalized(remote) == expected {
        return true;
    }
    let (name, _, local_body, _) = inventory::document(expected);
    let (other, _, remote_body, _) = inventory::document(remote);
    if name.is_none() || name != other {
        return false;
    }
    let local = substantial_lines(&local_body);
    let upstream = substantial_lines(&remote_body);
    let shared = local.intersection(&upstream).count();
    // Require many distinctive lines and substantial coverage of both versions.
    shared >= 20
        && shared * 100 >= 75 * local.len().min(upstream.len())
        && shared * 100 >= 30 * local.len().max(upstream.len())
}

async fn raw_text(
    client: &Client,
    slug: &str,
    branch: &str,
    path: &[&str],
) -> Result<Option<String>, SearchError> {
    let Some((owner, project)) = slug.split_once('/') else {
        return Ok(None);
    };
    let mut url = Url::parse("https://raw.githubusercontent.com").unwrap();
    url.path_segments_mut()
        .unwrap()
        .extend([owner, project, branch])
        .extend(path);
    let response = client.get(url).send().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let mut response = lookup::checked(response)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8(bytes).ok())
}

fn author_handle(text: &str) -> Option<String> {
    let text = normalized(text);
    let front = text.strip_prefix("---\n")?.split_once("\n---")?.0;
    let fields: serde_yaml::Value = serde_yaml::from_str(front).ok()?;
    let metadata = fields.get("metadata");
    if let Some(author) = fields
        .get("author")
        .or_else(|| metadata?.get("author"))
        .and_then(|v| v.as_str())
    {
        let handle = author.trim().trim_start_matches('@');
        if !handle.is_empty()
            && handle
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Some(handle.to_owned());
        }
    }
    let profile = Url::parse(metadata?.get("x")?.as_str()?).ok()?;
    if !matches!(profile.host_str(), Some("x.com" | "twitter.com")) {
        return None;
    }
    let handle = profile.path().trim_matches('/');
    (!handle.is_empty() && !handle.contains('/')).then(|| handle.to_owned())
}

async fn index_candidates(client: &Client, name: &str) -> Result<Vec<IndexedSkill>, SearchError> {
    let mut url = Url::parse("https://skills.sh/api/search").unwrap();
    url.query_pairs_mut()
        .append_pair("q", name)
        .append_pair("limit", "12");
    let response = client.get(url).send().await?;
    let mut results: SkillIndex = lookup::checked(response)?.json().await?;
    results
        .skills
        .retain(|entry| entry.skill_id == name && canonical_url(&entry.source).is_some());
    results
        .skills
        .sort_by_key(|entry| std::cmp::Reverse(entry.installs));
    Ok(results.skills)
}

fn canonical_url(slug: &str) -> Option<String> {
    let url = format!("https://github.com/{slug}");
    repository::github_url(&url).filter(|canonical| canonical == &url)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Match {
    url: String,
    exact: bool,
    attributed: bool,
}

// The same repository may occur via an old index entry and several copies.
// Count it once. Do not let an early fuzzy hit outrank a later exact match.
fn best_match(matches: Vec<Match>, preferred_owner: Option<&str>) -> Option<Match> {
    let score = |m: &Match| {
        let by_author = preferred_owner.is_some_and(|a| {
            m.url
                .split('/')
                .nth(3)
                .is_some_and(|o| o.eq_ignore_ascii_case(a))
        });
        (m.exact, m.attributed, by_author)
    };
    let best = matches.iter().max_by_key(|m| score(m))?;
    if matches
        .iter()
        .any(|m| score(m) == score(best) && !m.url.eq_ignore_ascii_case(&best.url))
    {
        return None;
    }
    Some(best.clone())
}

async fn verify_file(
    client: &Client,
    slug: &str,
    branch: &str,
    name: &str,
    expected: &str,
    indexed: bool,
) -> Result<Option<(bool, Option<String>)>, SearchError> {
    for path in [
        &["skills", name, "SKILL.md"][..],
        &[".agents", "skills", name, "SKILL.md"],
        &["skills", ".curated", name, "SKILL.md"],
        &["SKILL.md"],
        &[name, "SKILL.md"],
    ] {
        if let Some(text) = raw_text(client, slug, branch, path).await? {
            let exact = normalized(&text) == expected;
            if exact || (indexed && matches_version(expected, &text)) {
                return Ok(Some((exact, hints::declared_source(&text))));
            }
        }
    }
    Ok(None)
}

// Follow at most two hops: a copy may credit the old location, whose README
// points to the new one. Neither a link nor a matching name alone is evidence.
async fn trace(
    client: &Client,
    start: &str,
    branch: &str,
    name: &str,
    expected: &str,
    indexed: bool,
) -> Result<Option<Match>, SearchError> {
    let mut url = start.to_owned();
    let mut visited = HashSet::new();
    let mut best: Option<Match> = None;
    for depth in 0..=2 {
        if !visited.insert(url.to_ascii_lowercase()) {
            break;
        }
        let Some(slug) = url.strip_prefix("https://github.com/") else {
            break;
        };
        let branch = if depth == 0 { branch } else { "HEAD" };
        let next = match verify_file(client, slug, branch, name, expected, indexed).await? {
            Some((exact, source)) => {
                if exact || best.as_ref().is_none_or(|m| !m.exact) {
                    best = Some(Match {
                        url: url.clone(),
                        exact,
                        attributed: depth > 0,
                    });
                }
                source
            }
            None if indexed && depth < 2 => raw_text(client, slug, branch, &["README.md"])
                .await?
                .and_then(|readme| hints::moved_repository(&url, &readme)),
            None => None,
        };
        let Some(next) = next else { break };
        url = next;
    }
    Ok(best)
}

async fn client() -> Result<Client, SearchError> {
    Ok(crate::network::client_builder()
        .await
        .map_err(|_| SearchError::Network)?
        .user_agent("SkillsManager")
        .timeout(Duration::from_secs(8))
        .build()?)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        && !matches!(name, "." | "..")
}

async fn discover(name: &str, text: &str) -> Result<Option<String>, SearchError> {
    if !valid_name(name) {
        return Ok(None);
    }
    let client = client().await?;
    let expected = normalized(text);
    let (indexed, index_failed) = match index_candidates(&client, name).await {
        Ok(entries) => (entries, false),
        Err(error @ SearchError::RateLimited(_)) => return Err(error),
        Err(_) => (Vec::new(), true),
    };
    let mut matches = Vec::new();
    let mut checked = HashSet::new();
    for entry in indexed.iter().take(3) {
        let response = client
            .get(format!("https://api.github.com/repos/{}", entry.source))
            .send()
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            continue;
        }
        let repo: Candidate = lookup::checked(response)?.json().await?;
        let Some(url) = canonical_url(&repo.full_name) else {
            continue;
        };
        if repo.fork || !checked.insert(repo.full_name.to_ascii_lowercase()) {
            continue;
        }
        if let Some(hit) = trace(&client, &url, &repo.default_branch, name, &expected, true).await?
        {
            matches.push(hit);
        }
    }
    // The broader GitHub search can only supply exact matches. Avoid it when
    // the index already gave an exact match, even if the result is ambiguous.
    if !matches.iter().any(|m| m.exact) {
        let query = format!("{name} in:name,description fork:false");
        let mut search = Url::parse("https://api.github.com/search/repositories").unwrap();
        search
            .query_pairs_mut()
            .append_pair("q", &query)
            .append_pair("per_page", "3");
        let response = client.get(search).send().await?;
        let results: SearchResults = lookup::checked(response)?.json().await?;
        for repo in results.items {
            let Some(url) = canonical_url(&repo.full_name) else {
                continue;
            };
            if repo.fork || !checked.insert(repo.full_name.to_ascii_lowercase()) {
                continue;
            }
            if let Some(hit) =
                trace(&client, &url, &repo.default_branch, name, &expected, false).await?
            {
                matches.push(hit);
            }
        }
    }
    if matches.is_empty() && index_failed {
        return Err(SearchError::Network);
    }
    Ok(best_match(matches, author_handle(text).as_deref()).map(|m| m.url))
}

#[tauri::command]
pub fn load_repository_lookups() -> Result<lookup::LookupCache, String> {
    lookup::load(&ai::data_dir()?)
}

#[tauri::command]
pub async fn find_github_repository(
    directory: PathBuf,
    id: String,
    force: bool,
    session: State<'_, Session>,
) -> Result<Lookup, String> {
    // Serialize discoveries so a limit seen by one lookup blocks every queued lookup.
    let _gate = SEARCH_GATE.lock().await;
    let text = ai::scanned_document(&directory, &id, &session)?;
    let dir = ai::data_dir()?;
    if let Some(result) = lookup::cached(&dir, &id, force, lookup::now())? {
        return Ok(result);
    }
    let name = inventory::document(&text).0;
    let name = name
        .as_deref()
        .or_else(|| directory.file_name()?.to_str())
        .unwrap_or_default();
    let result = match discover(name, &text).await {
        Ok(Some(url)) => Lookup::Found { url },
        Ok(None) => Lookup::Missing {
            retry_at: lookup::now().saturating_add(lookup::MISSING_TTL),
        },
        Err(error) => error.outcome(lookup::now()),
    };
    let installed = ai::scanned_document(&directory, &id, &session).is_ok();
    lookup::store(&dir, &id, &result, installed)?;
    if !installed {
        return Err("技能内容已变化，请重新扫描".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_exact_sources_over_popular_copies_and_reject_equal_ties() {
        let hit = |url: &str, exact, attributed| Match {
            url: format!("https://github.com/{url}"),
            exact,
            attributed,
        };
        let original = hit("author/skills", true, false);
        let copy = hit("collection/skills", false, true);
        assert_eq!(
            best_match(vec![copy, original.clone()], Some("collection")),
            Some(original.clone())
        );
        let identical = hit("another/skills", true, false);
        assert!(best_match(vec![original.clone(), identical.clone()], None).is_none());
        assert_eq!(
            best_match(vec![identical.clone(), original.clone()], Some("Author")),
            Some(original.clone())
        );
        let traced = hit("author/skills", true, true);
        assert_eq!(
            best_match(vec![original, identical, traced.clone()], None),
            Some(traced)
        );
    }

    #[test]
    fn indexed_versions_need_matching_names_and_distinctive_body_content() {
        let lines = (0..32)
            .map(|n| format!("Implementation note {n}: preserve and verify example number {n}."))
            .collect::<Vec<_>>()
            .join("\n");
        let local = format!("---\nname: widget\n---\n{lines}");
        let newer = format!("{local}\nA newly documented example for this release.");
        assert!(matches_version(&local, &newer));
        assert!(!matches_version(
            &local,
            &newer.replace("name: widget", "name: other")
        ));
        assert!(!matches_version(
            &local,
            "---\nname: widget\n---\nUnrelated implementation"
        ));
    }
}
