//! Reconcile inferred sources after the local inventory is visible.
//! Nothing here changes the install lock or chooses an update target.
use super::{
    lookup::{self, Lookup, SearchError},
    trees::{self, SkillTree},
    Cache, Match, CACHE, SEARCH_GATE,
};
use crate::{ai, inventory, repository, Session};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::State;

static RECONCILE_GATE: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());
const TREES: &str = "repository-trees.json";
const DAY: u64 = 24 * 60 * 60;
const MAX_FETCHES: usize = 6;
const MAX_REVIEWS: usize = 4;

#[derive(Default)]
pub(crate) struct Plan {
    // Keep all eligible directories. A different installation of the very same
    // document may have its own explicit Git remote or lock entry.
    targets: BTreeMap<String, Vec<PathBuf>>,
    known: Vec<String>,
}

impl Plan {
    pub(crate) fn new(skills: &[inventory::Skill]) -> Self {
        let mut plan = Self::default();
        for skill in skills {
            if let Some(url) = &skill.repository {
                plan.known.push(url.clone());
            } else if !skill.digest.is_empty() {
                plan.targets
                    .entry(skill.digest.clone())
                    .or_default()
                    .push(skill.directory.clone());
            }
        }
        plan
    }

    fn repositories(&self, inferred: &Cache) -> Vec<String> {
        let mut counts = BTreeMap::new();
        for url in self
            .known
            .iter()
            .chain(self.targets.keys().filter_map(|id| inferred.get(id)))
        {
            if let Some(url) = repository::github_url(url) {
                let (_, count) = counts
                    .entry(url.to_ascii_lowercase())
                    .or_insert((url, 0usize));
                *count += 1;
            }
        }
        let mut ranked: Vec<_> = counts.into_values().collect();
        ranked.sort_by_key(|(_, count)| Reverse(*count));
        ranked.into_iter().map(|(url, _)| url).collect()
    }
}

#[derive(Serialize, Deserialize)]
struct CachedTree {
    checked: u64,
    tree: Option<SkillTree>,
}

type Index = BTreeMap<String, CachedTree>;

fn fresh(checked: u64, now: u64, ttl: u64) -> bool {
    checked <= now && now - checked < ttl
}

fn current(plan: &Arc<Plan>, session: &Session) -> bool {
    session
        .repository_plan
        .lock()
        .is_ok_and(|latest| Arc::ptr_eq(&latest, plan))
}

fn pause_on_limit(dir: &Path, error: SearchError) -> Result<(), String> {
    if let SearchError::RateLimited(retry_at) = error {
        lookup::store(dir, "", &Lookup::RateLimited { retry_at }, false)?;
    }
    Ok(())
}

async fn refresh_trees(
    dir: &Path,
    client: &reqwest::Client,
    repos: &[String],
    plan: &Arc<Plan>,
    session: &Session,
) -> Result<Index, String> {
    let mut index: Index = ai::read_json(dir, TREES)?;
    let now = lookup::now();
    let before = index.len();
    index.retain(|url, entry| repos.contains(url) && fresh(entry.checked, now, DAY));
    let mut changed = before != index.len();
    let pending: Vec<_> = repos
        .iter()
        .filter(|url| !index.contains_key(*url))
        .take(MAX_FETCHES)
        .collect();
    for url in pending {
        // Let manual lookups and update checks run between repositories.
        let _gate = SEARCH_GATE.lock().await;
        if !current(plan, session) || lookup::load(dir)?.rate_limit_until > lookup::now() {
            break;
        }
        let Some(slug) = url.strip_prefix("https://github.com/") else {
            continue;
        };
        match trees::fetch(client, slug).await {
            Ok(tree) => {
                index.insert(url.clone(), CachedTree { checked: now, tree });
                changed = true;
            }
            Err(error) => {
                pause_on_limit(dir, error)?;
                break;
            }
        }
    }
    if changed && current(plan, session) {
        ai::write_json(dir, TREES, &index)?;
    }
    Ok(index)
}

fn exact_matches(index: &Index, name: &str, text: &str) -> Vec<Match> {
    let ids = trees::blob_ids(text);
    index
        .iter()
        .filter(|(_, entry)| {
            entry
                .tree
                .as_ref()
                .is_some_and(|tree| tree.matches(name, &ids))
        })
        .map(|(url, _)| Match {
            url: url.clone(),
            exact: true,
            attributed: false,
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct Correction {
    directory: PathBuf,
    digest: String,
    url: String,
}

// The verified map is keyed by digest on disk. Only send directory-specific
// changes to the UI and discard results for files changed during network I/O.
fn commit(
    dir: &Path,
    plan: &Arc<Plan>,
    session: &Session,
    mut verified: Cache,
    deferred: &BTreeMap<String, u64>,
) -> Result<Vec<Correction>, String> {
    let mut changes = Vec::new();
    if !current(plan, session) {
        return Ok(changes);
    }
    verified.retain(|id, url| {
        let before = changes.len();
        for directory in &plan.targets[id] {
            if ai::scanned_document(directory, id, session).is_ok() {
                changes.push(Correction {
                    directory: directory.clone(),
                    digest: id.clone(),
                    url: url.clone(),
                });
            }
        }
        changes.len() > before
    });
    lookup::store_verified(dir, &verified, deferred)?;
    Ok(changes)
}

#[tauri::command]
pub async fn reconcile_repositories(
    session: State<'_, Session>,
) -> Result<Vec<Correction>, String> {
    let _serial = RECONCILE_GATE.lock().await;
    let dir = ai::data_dir()?;
    reconcile(&dir, &session).await
}

async fn reconcile(dir: &Path, session: &Session) -> Result<Vec<Correction>, String> {
    let plan = session
        .repository_plan
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    let cached: Cache = ai::read_json(dir, CACHE)?;
    let repos = plan.repositories(&cached);
    if repos.is_empty() || plan.targets.is_empty() {
        return Ok(vec![]);
    }
    let client = super::client().await.map_err(|_| "无法创建网络连接")?;
    let index = refresh_trees(dir, &client, &repos, &plan, session).await?;
    let history = lookup::load(dir)?;
    let now = lookup::now();
    let mut verified = Cache::new();
    let mut deferred = BTreeMap::new();
    let mut reviews = Vec::new();
    for (id, paths) in &plan.targets {
        let Some((directory, text)) = paths.iter().find_map(|p| {
            ai::scanned_document(p, id, session)
                .ok()
                .map(|text| (p, text))
        }) else {
            continue;
        };
        let Some(name) = inventory::document(&text)
            .0
            .or_else(|| directory.file_name()?.to_str().map(String::from))
        else {
            continue;
        };
        if !super::valid_name(&name) {
            continue;
        }
        let hits = exact_matches(&index, &name, &text);
        let old = cached.get(id).and_then(|url| repository::github_url(url));
        if let Some(old) = old {
            if hits.len() == 1 && hits[0].url.eq_ignore_ascii_case(&old) {
                continue;
            }
            if history.review_after.get(id).is_none_or(|&t| t <= now) {
                reviews.push((id, directory, name, old, hits));
            }
        } else if let Some(best) = super::best_match(hits, super::author_handle(&text).as_deref()) {
            verified.insert(id.clone(), best.url);
        }
    }

    // Validate formerly inferred URLs before replacing them. Prioritize conflicts
    // over periodic reviews, and preserve the offline result on any failure.
    reviews.sort_by_key(|(id, _, _, _, hits)| {
        (hits.is_empty(), history.review_after.get(*id).copied())
    });
    for (id, directory, name, old, mut hits) in reviews.into_iter().take(MAX_REVIEWS) {
        let _gate = SEARCH_GATE.lock().await;
        if !current(&plan, session) || lookup::load(dir)?.rate_limit_until > lookup::now() {
            break;
        }
        let Ok(text) = ai::scanned_document(directory, id, session) else {
            continue;
        };
        match super::trace(
            &client,
            &old,
            "HEAD",
            &name,
            &super::normalized(&text),
            true,
        )
        .await
        {
            Ok(Some(hit)) => hits.push(hit),
            Ok(None) => {}
            Err(SearchError::Network) => {
                deferred.insert(id.clone(), lookup::now() + lookup::ERROR_TTL);
                continue;
            }
            Err(error) => {
                pause_on_limit(dir, error)?;
                break;
            }
        }
        if let Some(best) = super::best_match(hits, super::author_handle(&text).as_deref()) {
            verified.insert(id.clone(), best.url);
        } else {
            // Do not let unreachable or ambiguous entries starve other reviews.
            deferred.insert(id.clone(), lookup::now() + DAY);
        }
    }
    let _gate = SEARCH_GATE.lock().await;
    commit(dir, &plan, session, verified, &deferred)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delete::ScannedEntry;
    use std::fs;

    const ORIGINAL: &str = "https://github.com/author/skills";
    const COPY: &str = "https://github.com/other/collection";
    const TEXT: &str = "---\nname: example\n---\nTest skill\n";

    fn setup(home: &Path) -> Session {
        for root in [".agents", ".cursor"] {
            let dir = home.join(root).join("skills/example");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), TEXT).unwrap();
        }
        fs::write(
            home.join(".agents/.skill-lock.json"),
            r#"{"skills":{"example":{"sourceType":"github","source":"author/skills"}}}"#,
        )
        .unwrap();
        let session = Session::default();
        let skills = inventory::scan(home).skills;
        *session.repository_plan.lock().unwrap() = Arc::new(Plan::new(&skills));
        for skill in skills {
            session.entries.lock().unwrap().insert(
                skill.directory,
                ScannedEntry {
                    target: skill.target,
                    root: skill.root,
                    linked: skill.linked,
                    lock_name: skill.lock_name,
                },
            );
        }
        session
    }

    fn cached_tree() -> CachedTree {
        CachedTree {
            checked: lookup::now(),
            tree: Some(SkillTree::from_paths(&[("skills/example/SKILL.md", TEXT)])),
        }
    }

    #[test]
    fn offline_hash_match_repairs_missing_but_skips_the_locked_installation() {
        let home = tempfile::tempdir().unwrap();
        let session = setup(home.path());
        let dir = home.path().join("data");
        let digest = ai::digest(TEXT);
        let until = lookup::now() + 600;
        ai::write_json(
            &dir,
            TREES,
            &Index::from([(ORIGINAL.into(), cached_tree())]),
        )
        .unwrap();
        lookup::store(&dir, &digest, &Lookup::Missing { retry_at: until }, true).unwrap();
        lookup::store(&dir, "", &Lookup::RateLimited { retry_at: until }, false).unwrap();
        let updates = tauri::async_runtime::block_on(reconcile(&dir, &session)).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates[0].directory,
            home.path().join(".cursor/skills/example")
        );
        assert_eq!(updates[0].url, ORIGINAL);
        let history = lookup::load(&dir).unwrap();
        assert_eq!(history.rate_limit_until, until);
        assert!(!history.entries.contains_key(&digest));
        assert_eq!(
            ai::read_json::<Cache>(&dir, CACHE).unwrap()[&digest],
            ORIGINAL
        );
    }

    #[test]
    fn tied_hashes_do_not_pick_the_first_repository_or_discard_offline_cache() {
        let home = tempfile::tempdir().unwrap();
        let session = setup(home.path());
        let dir = home.path().join("data");
        let digest = ai::digest(TEXT);
        let index = Index::from([
            (ORIGINAL.into(), cached_tree()),
            (COPY.into(), cached_tree()),
        ]);
        assert!(super::super::best_match(exact_matches(&index, "example", TEXT), None).is_none());
        ai::write_json(&dir, TREES, &index).unwrap();
        ai::write_json(&dir, CACHE, &Cache::from([(digest.clone(), COPY.into())])).unwrap();
        lookup::store(
            &dir,
            "",
            &Lookup::RateLimited {
                retry_at: lookup::now() + 600,
            },
            false,
        )
        .unwrap();
        assert!(tauri::async_runtime::block_on(reconcile(&dir, &session))
            .unwrap()
            .is_empty());
        assert_eq!(ai::read_json::<Cache>(&dir, CACHE).unwrap()[&digest], COPY);
    }

    #[test]
    fn changed_files_and_obsolete_scans_cannot_write_back() {
        let home = tempfile::tempdir().unwrap();
        let session = setup(home.path());
        let plan = session.repository_plan.lock().unwrap().clone();
        let verified = Cache::from([(ai::digest(TEXT), ORIGINAL.into())]);
        let dir = home.path().join("data");
        let file = home.path().join(".cursor/skills/example/SKILL.md");
        fs::write(&file, "edited").unwrap();
        assert!(
            commit(&dir, &plan, &session, verified.clone(), &BTreeMap::new())
                .unwrap()
                .is_empty()
        );
        fs::write(file, TEXT).unwrap();
        *session.repository_plan.lock().unwrap() = Arc::default();
        assert!(commit(&dir, &plan, &session, verified, &BTreeMap::new())
            .unwrap()
            .is_empty());
        assert!(!dir.join(CACHE).exists());
    }
}
