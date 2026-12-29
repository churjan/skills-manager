mod content_hash;
pub mod protection;
use content_hash::ContentHash;

use super::{
    lookup::{self, Lookup, SearchError},
    SEARCH_GATE,
};
use crate::{ai, repository};
use reqwest::{header::ACCEPT, Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const UPDATES: &str = "skill-updates.json";
const UPDATE_TTL: u64 = 24 * 60 * 60;
const MAX_LOCAL_WALK_DEPTH: usize = 8;
const MAX_MARKERS: usize = 6;
const MAX_AUTO_BLOBS: usize = 64;
const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;

static UPDATE_GATE: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());
pub(crate) static APPLY_GATE: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RepoTree {
    checked_at: u64,
    folders: BTreeMap<String, Option<String>>,
    #[serde(default)]
    markers: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    content_hashes: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct UpdateReport {
    updates: BTreeMap<String, SkillUpdate>,
    incomplete: bool,
}

impl RepoTree {
    fn fresh(&self, now: u64, wanted: &[&str], force: bool) -> bool {
        !force && self.checked_at <= now
            && now < self.checked_at.saturating_add(UPDATE_TTL)
            && wanted.iter().all(|folder| {
                self.folders.contains_key(*folder) && self.markers.contains_key(*folder)
            })
    }

    fn upstream(&self, skill: &repository::Tracked) -> Option<&str> {
        let tree = self.folders.get(&skill.folder)?.as_deref()?;
        match skill.hash.len() {
            40 => Some(tree),
            64 => self.content_hashes.get(&skill.folder).map(String::as_str),
            _ => None,
        }
    }
}

type Cache = BTreeMap<String, RepoTree>;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateStatus {
    Latest,
    Auto,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUpdate {
    pub status: UpdateStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
}

#[derive(Deserialize)]
struct Tree {
    sha: String,
    #[serde(default)]
    truncated: bool,
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    mode: String,
    sha: String,
}

const COMPLEX_DIRS: &[&str] = &[
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    ".conda",
    ".pixi",
    ".git",
    "scripts",
    "bin",
];

const COMPLEX_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "requirements.txt",
    "pyproject.toml",
    "uv.lock",
    "poetry.lock",
    "pipfile",
    "setup.py",
    "setup.cfg",
    "environment.yml",
    "environment.yaml",
    "cargo.toml",
    "go.mod",
    "gemfile",
    "composer.json",
    "dockerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "makefile",
    "justfile",
    ".env",
    "install.sh",
    "install.ps1",
    "install.bat",
    "install.cmd",
    "setup.sh",
    "setup.ps1",
    "setup.bat",
    "setup.cmd",
];

const COMPLEX_EXTENSIONS: &[&str] = &[
    ".py", ".sh", ".bash", ".zsh", ".ps1", ".bat", ".cmd", ".exe", ".dll", ".so", ".dylib",
];

const DOC_ONLY_CONTAINERS: &[&str] = &["templates", "examples", "references"];

fn classify_relative_path(relative: &str, is_dir: bool) -> Option<String> {
    let parts: Vec<&str> = relative
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }

    let dir_count = if is_dir { parts.len() } else { parts.len() - 1 };
    for &segment in &parts[..dir_count] {
        let lower = segment.to_ascii_lowercase();
        if COMPLEX_DIRS.contains(&lower.as_str()) {
            return Some(format!("{segment}/"));
        }
    }

    if is_dir {
        return None;
    }

    let file_name = *parts.last()?;
    let lower_file = file_name.to_ascii_lowercase();
    if COMPLEX_FILES.contains(&lower_file.as_str()) || lower_file.starts_with(".env.") {
        return Some(file_name.to_owned());
    }

    let in_doc_container = parts[..dir_count]
        .iter()
        .any(|dir| DOC_ONLY_CONTAINERS.contains(&dir.to_ascii_lowercase().as_str()));
    if !in_doc_container
        && COMPLEX_EXTENSIONS
            .iter()
            .any(|ext| lower_file.ends_with(ext))
    {
        return Some(file_name.to_owned());
    }

    None
}

fn collect_local_markers(
    root: &Path,
    current: &Path,
    depth: usize,
    markers: &mut BTreeSet<String>,
) {
    if depth > MAX_LOCAL_WALK_DEPTH || markers.len() >= MAX_MARKERS {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        if markers.len() >= MAX_MARKERS {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            markers.insert("软链接".to_owned());
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy();
        let is_dir = meta.is_dir();
        if let Some(marker) = classify_relative_path(&rel_str, is_dir) {
            markers.insert(marker);
            if is_dir {
                continue;
            }
        }
        if is_dir {
            collect_local_markers(root, &path, depth + 1, markers);
        }
    }
}

fn local_markers(dir: &Path) -> Vec<String> {
    let mut markers = BTreeSet::new();
    collect_local_markers(dir, dir, 0, &mut markers);
    markers.into_iter().take(MAX_MARKERS).collect()
}

fn entry_relative_to_folder<'a>(entry_path: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        Some(entry_path)
    } else {
        entry_path
            .strip_prefix(folder)
            .and_then(|rest| rest.strip_prefix('/'))
    }
}

fn upstream_markers(tree: Option<&Tree>, folder: &str) -> Vec<String> {
    let Some(tree) = tree else {
        return Vec::new();
    };
    if tree.truncated {
        return vec!["仓库文件树过大".to_owned()];
    }
    let mut markers = BTreeSet::new();
    let mut blob_count = 0usize;
    for entry in &tree.tree {
        let Some(rel) = entry_relative_to_folder(&entry.path, folder) else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        if entry.mode == "120000" || entry.kind == "commit" {
            markers.insert("符号链接/子模块".to_owned());
            continue;
        }
        let is_dir = entry.kind == "tree";
        if entry.kind == "blob" {
            blob_count += 1;
        }
        if let Some(marker) = classify_relative_path(rel, is_dir) {
            markers.insert(marker);
        }
    }
    if blob_count > MAX_AUTO_BLOBS {
        markers.insert(format!("文件数量超过 {MAX_AUTO_BLOBS} 个"));
    }
    markers.into_iter().take(MAX_MARKERS).collect()
}

fn folders(tree: Option<&Tree>, wanted: &[&str]) -> BTreeMap<String, Option<String>> {
    wanted
        .iter()
        .map(|&folder| {
            let sha = tree.and_then(|tree| {
                if folder.is_empty() {
                    return Some(tree.sha.clone());
                }
                tree.tree
                    .iter()
                    .find(|entry| entry.kind == "tree" && entry.path == folder)
                    .map(|entry| entry.sha.clone())
            });
            (folder.to_owned(), sha)
        })
        .collect()
}

fn folder_markers(tree: Option<&Tree>, wanted: &[&str]) -> BTreeMap<String, Vec<String>> {
    wanted
        .iter()
        .map(|&folder| (folder.to_owned(), upstream_markers(tree, folder)))
        .collect()
}

async fn fetch(client: &Client, repo: &str) -> Result<Option<Tree>, SearchError> {
    let response = client
        .get(format!(
            "https://api.github.com/repos/{repo}/git/trees/HEAD?recursive=1"
        ))
        .send()
        .await?;
    // Deleted, private and empty repositories cannot report a newer version.
    if matches!(response.status(), StatusCode::NOT_FOUND | StatusCode::CONFLICT) {
        return Ok(None);
    }
    Ok(Some(lookup::checked(response)?.json().await?))
}

// Only content-hash installations need the bytes. Reuse a previously computed
// digest for the same Git tree and verify blobs in case HEAD moves mid-scan.
async fn remote_content_hash(
    client: &Client, data: &Path, raw_base: &str, repo: &str, tree: &Tree, folder: &str,
) -> Result<String, String> {
    let mut hash = ContentHash::default();
    let mut total = 0;
    let mut files = 0;
    let mut has_skill = false;
    for entry in &tree.tree {
        let Some(relative) = entry_relative_to_folder(&entry.path, folder) else { continue };
        if entry.kind == "tree" || ContentHash::excluded(relative) { continue; }
        files += 1;
        if files > MAX_AUTO_BLOBS || entry.kind != "blob" || entry.mode == "120000" {
            return Err("无法校验上游文件".into());
        }
        validate_relative_path(&entry.path)?;
        let bytes = download_file(client, data, raw_base, repo, "HEAD", &entry.path, &mut total).await?;
        let blob: String = protection::object("blob", &bytes).iter().map(|b| format!("{b:02x}")).collect();
        if blob != entry.sha {
            return Err("检查期间上游文件发生变化".into());
        }
        has_skill |= relative == "SKILL.md";
        hash.add(relative, bytes);
    }
    if !has_skill { return Err("缺少 SKILL.md".into()); }
    Ok(hash.finish())
}

#[tauri::command]
pub async fn check_skill_updates(force: bool) -> Result<UpdateReport, String> {
    let _updates = UPDATE_GATE.lock().await;
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let managed = home.join(".agents/skills");
    let tracked: Vec<_> = repository::installed(&home)
        .into_iter()
        .filter(|(name, _)| managed.join(name).join("SKILL.md").is_file())
        .filter_map(|(name, entry)| Some((name, entry.tracked?)))
        .collect();
    let mut groups = BTreeMap::<&str, Vec<&str>>::new();
    let mut portable = BTreeSet::new();
    for (_, skill) in &tracked {
        groups.entry(&skill.repo).or_default().push(&skill.folder);
        if skill.hash.len() == 64 {
            portable.insert((skill.repo.as_str(), skill.folder.as_str()));
        }
    }
    let dir = ai::data_dir()?;
    let mut cache: Cache = ai::read_json(&dir, UPDATES)?;
    let now = lookup::now();
    let mut client = None;
    let mut incomplete = false;
    for (&repo, wanted) in &groups {
        let needs_hash = |folder: &str| portable.contains(&(repo, folder));
        if cache.get(repo).is_some_and(|cached| cached.fresh(now, wanted, force)
            && wanted.iter().all(|&f| !needs_hash(f) || cached.content_hashes.contains_key(f)
                || cached.folders.get(f).is_some_and(Option::is_none))) {
            continue;
        }
        let _gate = SEARCH_GATE.lock().await;
        if lookup::load(&dir)?.rate_limit_until > now {
            incomplete = true;
            break;
        }
        if client.is_none() {
            client = Some(super::client().await.map_err(|_| "无法创建网络连接")?);
        }
        let client = client.as_ref().unwrap();
        match fetch(client, repo).await {
            Ok(tree) => {
                let folders = folders(tree.as_ref(), wanted);
                let markers = folder_markers(tree.as_ref(), wanted);
                let mut content_hashes = BTreeMap::new();
                incomplete |= tree.as_ref().is_none_or(|t| t.truncated) || folders.values().any(Option::is_none);
                if let Some(tree) = tree.as_ref().filter(|t| !t.truncated) {
                    for (folder, sha) in &folders {
                        if sha.is_none() || !needs_hash(folder) { continue; }
                        if let Some(saved) = cache.get(repo).filter(|c| c.folders.get(folder) == Some(sha))
                            .and_then(|c| c.content_hashes.get(folder)) {
                            content_hashes.insert(folder.clone(), saved.clone());
                            continue;
                        }
                        match remote_content_hash(client, &dir, "https://raw.githubusercontent.com", repo, tree, folder).await {
                            Ok(hash) => { content_hashes.insert(folder.clone(), hash); }
                            Err(_) => incomplete = true,
                        }
                    }
                }
                cache.insert(
                    repo.to_owned(),
                    RepoTree {
                        checked_at: now,
                        folders,
                        markers,
                        content_hashes,
                    },
                );
            }
            Err(SearchError::RateLimited(retry_at)) => {
                lookup::store(&dir, "", &Lookup::RateLimited { retry_at }, false)?;
                incomplete = true;
                break;
            }
            // Keep any older result and retry this repository on the next scan.
            Err(SearchError::Network) => incomplete = true,
        }
    }
    cache.retain(|repo, _| groups.contains_key(repo.as_str()));
    ai::write_json(&dir, UPDATES, &cache)?;
    let updates = tracked
        .iter()
        .filter_map(|(name, skill)| {
            let repo_cache = cache.get(&skill.repo)?;
            let upstream = repo_cache.upstream(skill)?;
            if upstream == skill.hash {
                return Some((
                    name.clone(),
                    SkillUpdate {
                        status: UpdateStatus::Latest,
                        markers: Vec::new(),
                    },
                ));
            }
            let mut combined = BTreeSet::new();
            for marker in local_markers(&managed.join(name)) {
                combined.insert(marker);
            }
            if let Some(upstream_list) = repo_cache.markers.get(&skill.folder) {
                for marker in upstream_list {
                    combined.insert(marker.clone());
                }
            }
            let markers: Vec<String> = combined.into_iter().take(MAX_MARKERS).collect();
            let status = if markers.is_empty() {
                UpdateStatus::Auto
            } else {
                UpdateStatus::Manual
            };
            Some((name.clone(), SkillUpdate { status, markers }))
        })
        .collect();
    Ok(UpdateReport { updates, incomplete })
}

fn validate_skill_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', '\0', ':'])
    {
        return Err("无效的技能名称".into());
    }
    Ok(())
}

fn validate_relative_path(relative: &str) -> Result<PathBuf, String> {
    if relative.is_empty()
        || relative.starts_with(['/', '\\'])
        || relative.contains(['\\', '\0', ':'])
    {
        return Err("上游包含不安全的文件路径".into());
    }
    let path = Path::new(relative);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            _ => return Err("上游包含不安全的文件路径".into()),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("上游包含无效的文件路径".into());
    }
    Ok(clean)
}

fn map_search_error(data_dir: &Path, err: SearchError) -> String {
    match err {
        SearchError::RateLimited(retry_at) => {
            let _ = lookup::store(data_dir, "", &Lookup::RateLimited { retry_at }, false);
            "GitHub API 请求受限，请稍后再试".into()
        }
        SearchError::Network => "连接 GitHub 失败，请检查网络或代理设置".into(),
    }
}

pub(crate) fn format_utc_timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    chrono::DateTime::from_timestamp(now.as_secs() as i64, now.subsec_nanos())
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".into())
}

struct TempDirGuard(Option<PathBuf>);

impl TempDirGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn disarm(&mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

async fn apply_skill_update(
    home: &Path,
    data_dir: &Path,
    client: &Client,
    api_base: &str,
    raw_base: &str,
    name: &str,
    approval: &protection::Approval,
) -> Result<String, String> {
    let current = protection::Current::load(home, name)?;
    let tracked = &current.tracked;
    let skill_dir = &current.path;

    let managed = home.join(".agents/skills");
    let (owner, project) = tracked
        .repo
        .split_once('/')
        .ok_or("无效的上游仓库地址")?;

    let local = local_markers(skill_dir);
    if !local.is_empty() {
        return Err(format!(
            "检测到环境或依赖文件（{}），已中止自动更新，请手动更新",
            local.join("、")
        ));
    }

    current.check_update(home, approval)?;
    if lookup::load(data_dir)?.rate_limit_until > lookup::now() {
        return Err("GitHub API 请求受限，请稍后再试".into());
    }

    let mut commit_url = Url::parse(api_base).map_err(|_| "无效的 API 地址")?;
    commit_url
        .path_segments_mut()
        .map_err(|_| "无效的 API 地址")?
        .extend(["repos", owner, project, "commits", "HEAD"]);
    let commit_res = client
        .get(commit_url)
        .header(ACCEPT, "application/vnd.github.sha")
        .send()
        .await
        .map_err(|e| map_search_error(data_dir, e.into()))?;
    let commit_sha = lookup::checked(commit_res)
        .map_err(|e| map_search_error(data_dir, e))?
        .text()
        .await
        .map_err(|_| "读取上游提交信息失败")?
        .trim()
        .to_owned();
    if commit_sha.len() != 40 || !commit_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("上游返回的提交校验码无效".into());
    }

    let mut tree_url = Url::parse(api_base).map_err(|_| "无效的 API 地址")?;
    tree_url
        .path_segments_mut()
        .map_err(|_| "无效的 API 地址")?
        .extend(["repos", owner, project, "git", "trees", &commit_sha]);
    tree_url.query_pairs_mut().append_pair("recursive", "1");
    let tree_res = client
        .get(tree_url)
        .send()
        .await
        .map_err(|e| map_search_error(data_dir, e.into()))?;
    let tree: Tree = lookup::checked(tree_res)
        .map_err(|e| map_search_error(data_dir, e))?
        .json()
        .await
        .map_err(|_| "解析上游目录树失败")?;
    if tree.truncated {
        return Err("上游仓库文件树过大，暂不支持自动更新，请手动更新".into());
    }

    let upstream_sha = if tracked.folder.is_empty() {
        tree.sha.clone()
    } else {
        tree.tree
            .iter()
            .find(|entry| entry.kind == "tree" && entry.path == tracked.folder)
            .map(|entry| entry.sha.clone())
            .ok_or("上游仓库中已找不到该技能目录")?
    };

    if upstream_sha == tracked.hash {
        return Err("上游版本未变化，已保留本地文件".into());
    }
    let remote_markers = upstream_markers(Some(&tree), &tracked.folder);
    if !remote_markers.is_empty() {
        return Err(format!(
            "上游更新包含环境或依赖特征（{}），请手动更新",
            remote_markers.join("、")
        ));
    }

    let mut files = Vec::new();
    let mut has_skill_md = false;
    for entry in &tree.tree {
        if entry.kind != "blob" {
            continue;
        }
        let Some(rel_str) = entry_relative_to_folder(&entry.path, &tracked.folder) else {
            continue;
        };
        if rel_str.is_empty() {
            continue;
        }
        let rel_path = validate_relative_path(rel_str)?;
        if rel_str == "SKILL.md" {
            has_skill_md = true;
        }
        files.push((entry.path.as_str(), rel_path));
    }
    if !has_skill_md {
        return Err("上游目录中缺少 SKILL.md，已取消更新".into());
    }
    if files.len() > MAX_AUTO_BLOBS {
        return Err("上游文件数量过多，请手动更新".into());
    }

    let tmp_root = managed.join(".skills-manager-tmp");
    protection::ensure_directory(&tmp_root)?;
    let staging = tmp_root.join(format!("stage-{name}-{}", Uuid::new_v4()));
    fs::create_dir(&staging).map_err(|e| format!("无法创建暂存目录：{e}"))?;
    let mut staging_guard = TempDirGuard::new(staging.clone());

    let mut total_bytes = 0usize;
    let mut portable = (tracked.hash.len() == 64).then(ContentHash::default);
    for (repo_path, rel_path) in files {
        let bytes = download_file(client, data_dir, raw_base, &tracked.repo, &commit_sha, repo_path, &mut total_bytes).await?;
        let dest = staging.join(&rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
        }
        fs::write(&dest, &bytes).map_err(|e| format!("无法写入临时文件：{e}"))?;
        if let Some(hash) = &mut portable {
            hash.add(&rel_path.to_string_lossy().replace('\\', "/"), bytes);
        }
    }

    crate::inventory::read_document(&staging.join("SKILL.md"))
        .map_err(|e| format!("下载的 SKILL.md 无效：{e}"))?;

    let content_hash = portable.map(ContentHash::finish);
    let installed_hash = content_hash.as_ref().unwrap_or(&upstream_sha).clone();
    if installed_hash == tracked.hash {
        return Err("上游版本未变化，已保留本地文件".into());
    }
    current.install(home, data_dir, &staging, &installed_hash, &commit_sha)?;
    staging_guard.disarm();
    let _ = fs::remove_dir(&tmp_root);

    if let Ok(mut cache) = ai::read_json::<Cache>(data_dir, UPDATES) {
        let entry = cache.entry(tracked.repo.clone()).or_default();
        entry.folders.insert(tracked.folder.clone(), Some(upstream_sha));
        if let Some(hash) = &content_hash {
            entry.content_hashes.insert(tracked.folder.clone(), hash.clone());
        } else {
            entry.content_hashes.remove(&tracked.folder);
        }
        entry.markers.insert(tracked.folder.clone(), Vec::new());
        let _ = ai::write_json(data_dir, UPDATES, &cache);
    }

    Ok(installed_hash)
}

async fn download_file(
    client: &Client, data: &Path, raw_base: &str, repo: &str, revision: &str,
    path: &str, total: &mut usize,
) -> Result<Vec<u8>, String> {
    let mut url = Url::parse(raw_base).map_err(|_| "无效的下载基地址")?;
    url.path_segments_mut().map_err(|_| "无效的下载基地址")?
        .extend(repo.split('/')).push(revision).extend(path.split('/'));
    let error = |e| map_search_error(data, e);
    let response = client.get(url).send().await.map_err(|e| error(e.into()))?;
    let mut response = lookup::checked(response).map_err(error)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| error(e.into()))? {
        if bytes.len() + chunk.len() > MAX_FILE_BYTES {
            return Err("单个文件超过 5 MiB 限制，已中止自动更新".into());
        }
        *total = total.saturating_add(chunk.len());
        if *total > MAX_TOTAL_BYTES {
            return Err("技能总大小超过 16 MiB 限制，已中止自动更新".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn update_skill(name: String, revision: String, confirm_modified: bool) -> Result<String, String> {
    let _apply = APPLY_GATE.lock().await;
    let _updates = UPDATE_GATE.lock().await;
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let data_dir = ai::data_dir()?;
    let client = super::client().await.map_err(|_| "无法创建网络连接")?;
    apply_skill_update(
        &home,
        &data_dir,
        &client,
        "https://api.github.com",
        "https://raw.githubusercontent.com",
        &name,
        &protection::Approval { revision, confirm_modified },
    )
    .await
}

fn changes_url(skill: &repository::Tracked) -> Option<String> {
    let mut url = Url::parse(&format!("https://github.com/{}", skill.repo)).ok()?;
    url.path_segments_mut()
        .ok()?
        .extend(["commits", "HEAD"])
        .extend(skill.folder.split('/').filter(|part| !part.is_empty()));
    Some(url.into())
}

async fn fetch_upstream_time(
    client: &Client,
    api_base: &str,
    skill: &repository::Tracked,
) -> Result<Option<i64>, SearchError> {
    let mut url = Url::parse(&format!("{api_base}/repos/{}/commits", skill.repo))
        .map_err(|_| SearchError::Network)?;
    url.query_pairs_mut().append_pair("per_page", "1");
    // Only a skill installed at the repository root follows every commit.
    if !skill.folder.is_empty() {
        url.query_pairs_mut().append_pair("path", &skill.folder);
    }
    let response = client.get(url).send().await?;
    if matches!(response.status(), StatusCode::NOT_FOUND | StatusCode::CONFLICT) {
        return Ok(None);
    }
    let commits: serde_json::Value = lookup::checked(response)?.json().await?;
    Ok(commits
        .pointer("/0/commit/committer/date")
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date.as_str()?).ok())
        .map(|date| date.timestamp_millis()))
}

#[tauri::command]
pub async fn skill_upstream_time(name: String) -> Result<Option<i64>, String> {
    validate_skill_name(&name)?;
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let Some(skill) = repository::installed(&home)
        .remove(&name)
        .and_then(|entry| entry.tracked)
    else {
        return Ok(None);
    };
    let dir = ai::data_dir()?;
    let _gate = SEARCH_GATE.lock().await;
    if lookup::load(&dir)?.rate_limit_until > lookup::now() {
        return Ok(None);
    }
    let client = super::client().await.map_err(|_| "无法创建网络连接")?;
    fetch_upstream_time(&client, "https://api.github.com", &skill)
        .await
        .map_err(|err| map_search_error(&dir, err))
}

/// Open the upstream history of an installed skill so its changes can be reviewed.
#[tauri::command]
pub async fn open_skill_changes(name: String) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let url = repository::installed(&home)
        .remove(&name)
        .and_then(|entry| entry.tracked)
        .and_then(|skill| changes_url(&skill))
        .ok_or("找不到这个技能的上游记录")?;
    crate::open_in_default_app(&url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn folders_use_the_root_tree_or_matching_subtrees() {
        let tree = Tree {
            sha: "root".into(),
            truncated: false,
            tree: vec![
                TreeEntry {
                    path: "skills/a".into(),
                    kind: "tree".into(),
                    mode: "040000".into(),
                    sha: "a1".into(),
                },
                TreeEntry {
                    path: "skills/b".into(),
                    kind: "blob".into(),
                    mode: "100644".into(),
                    sha: "b1".into(),
                },
            ],
        };
        let found = folders(Some(&tree), &["", "skills/a", "skills/b", "skills/c"]);
        assert_eq!(found[""].as_deref(), Some("root"));
        assert_eq!(found["skills/a"].as_deref(), Some("a1"));
        assert_eq!(found["skills/b"], None);
        assert_eq!(found["skills/c"], None);
        assert_eq!(folders(None, &["skills/a"])["skills/a"], None);
    }

    #[test]
    fn change_history_points_at_the_skill_folder() {
        let skill = |folder: &str| repository::Tracked {
            repo: "org/tool".into(),
            folder: folder.into(),
            hash: "abc".into(),
        };
        assert_eq!(
            changes_url(&skill("skills/my skill")).as_deref(),
            Some("https://github.com/org/tool/commits/HEAD/skills/my%20skill")
        );
        assert_eq!(
            changes_url(&skill("")).as_deref(),
            Some("https://github.com/org/tool/commits/HEAD")
        );
    }

    #[test]
    fn classifies_lightweight_and_complex_skills_for_local_and_upstream() {
        let temp = tempfile::tempdir().unwrap();
        let light = temp.path().join("light");
        fs::create_dir_all(light.join("references")).unwrap();
        fs::create_dir_all(light.join("templates")).unwrap();
        fs::write(light.join("SKILL.md"), "# Light").unwrap();
        fs::write(light.join("references/guide.md"), "Docs").unwrap();
        fs::write(light.join("templates/example.py"), "print('example')").unwrap();
        assert!(local_markers(&light).is_empty());

        let complex = temp.path().join("complex");
        fs::create_dir_all(complex.join("scripts")).unwrap();
        fs::create_dir_all(complex.join(".venv/lib")).unwrap();
        fs::write(complex.join("SKILL.md"), "# Complex").unwrap();
        fs::write(complex.join("requirements.txt"), "httpx\n").unwrap();
        fs::write(complex.join("scripts/run.py"), "pass").unwrap();
        let markers = local_markers(&complex);
        assert!(markers.contains(&".venv/".to_owned()));
        assert!(markers.contains(&"requirements.txt".to_owned()));
        assert!(markers.contains(&"scripts/".to_owned()));

        let tree = Tree {
            sha: "root".into(),
            truncated: false,
            tree: vec![
                TreeEntry { path: "skills/light/SKILL.md".into(), kind: "blob".into(), mode: "100644".into(), sha: "1".into() },
                TreeEntry { path: "skills/light/templates/demo.sh".into(), kind: "blob".into(), mode: "100644".into(), sha: "2".into() },
                TreeEntry { path: "skills/complex/SKILL.md".into(), kind: "blob".into(), mode: "100644".into(), sha: "3".into() },
                TreeEntry { path: "skills/complex/scripts".into(), kind: "tree".into(), mode: "040000".into(), sha: "4".into() },
                TreeEntry { path: "skills/complex/scripts/fetch.py".into(), kind: "blob".into(), mode: "100644".into(), sha: "5".into() },
                TreeEntry { path: "skills/complex/helper.py".into(), kind: "blob".into(), mode: "100644".into(), sha: "6".into() },
            ],
        };
        assert!(upstream_markers(Some(&tree), "skills/light").is_empty());
        let remote = upstream_markers(Some(&tree), "skills/complex");
        assert!(remote.contains(&"scripts/".to_owned()));
        assert!(remote.contains(&"helper.py".to_owned()));
    }

    pub(super) fn spawn_mock_github(routes: Vec<(String, &'static str, String)>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for _ in 0..routes.len() {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&socket);
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let path = request_line.split_whitespace().nth(1).unwrap_or("");
                let (_, content_type, body) = routes
                    .iter()
                    .find(|(expected, _, _)| expected == path)
                    .unwrap_or_else(|| panic!("unexpected path: {path}"));
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn upstream_time_uses_the_last_commit_for_the_skill_path() {
        let (base, server) = spawn_mock_github(vec![
            (
                "/repos/org/tool/commits?per_page=1&path=skills%2Fmy+skill".into(),
                "application/json",
                json!([{"commit": {
                    "author": {"date": "2020-01-01T00:00:00Z"},
                    "committer": {"date": "2026-12-14T18:40:00+08:00"}
                }}]).to_string(),
            ),
            ("/repos/org/tool/commits?per_page=1".into(), "application/json", "[]".into()),
        ]);
        let client = Client::builder().no_proxy().build().unwrap();
        let fetch = |folder: &str| {
            let skill = repository::Tracked {
                repo: "org/tool".into(),
                folder: folder.into(),
                hash: "abc".into(),
            };
            tauri::async_runtime::block_on(fetch_upstream_time(&client, &base, &skill)).unwrap()
        };
        let expected = chrono::DateTime::parse_from_rfc3339("2026-12-14T10:40:00Z").unwrap();
        assert_eq!(fetch("skills/my skill"), Some(expected.timestamp_millis()));
        assert_eq!(fetch(""), None);
        server.join().unwrap();
    }

    #[test]
    fn manual_checks_bypass_fresh_tree_cache_and_hashes_are_never_mixed() {
        let mut cache = RepoTree { checked_at: 10, ..Default::default() };
        let mut skill = repository::Tracked {
            repo: "org/demo".into(), folder: "demo".into(), hash: "a".repeat(40),
        };
        cache.folders.insert("demo".into(), Some(skill.hash.clone()));
        cache.markers.insert("demo".into(), vec![]);
        assert!(cache.fresh(11, &["demo"], false));
        assert!(!cache.fresh(11, &["demo"], true));
        assert!(!cache.fresh(10 + UPDATE_TTL, &["demo"], false));
        assert_eq!(cache.upstream(&skill), Some(skill.hash.as_str()));
        skill.hash = "b".repeat(64);
        assert_eq!(cache.upstream(&skill), None);
        cache.content_hashes.insert("demo".into(), skill.hash.clone());
        assert_eq!(cache.upstream(&skill), Some(skill.hash.as_str()));
        skill.hash = "unknown".into();
        assert_eq!(cache.upstream(&skill), None);
    }

    #[test]
    fn portable_hash_matches_upstream_and_survives_update_and_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let data = home.join("data");
        let path = home.join(".agents/skills/demo");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("SKILL.md"), "# hi\r\n").unwrap();
        let old = "93c36952d8843b33e68ae970ebabcc03e1687c9bb0dd1ecaf357060318952f55";
        let record = json!({"source":"org/tool", "sourceType":"github",
            "skillPath":"demo/SKILL.md", "computedHash":old});
        ai::write_json(&home.join(".agents"), ".skill-lock.json", &json!({"skills":{"demo":record}})).unwrap();
        let current = protection::Current::load(home, "demo").unwrap();
        let approval = protection::Approval { revision: current.revision(), confirm_modified: false };
        current.check_update(home, &approval).unwrap();
        let commit = "1".repeat(40);
        let text = "---\nname: demo\n---\nnew";
        let blob: String = protection::object("blob", text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let body = json!({"sha":"root","tree":[
            {"path":"demo", "type":"tree", "sha":"tree"},
            {"path":"demo/SKILL.md","type":"blob","sha":blob}
        ]});
        let (base, server) = spawn_mock_github(vec![
            ("/org/tool/HEAD/demo/SKILL.md".into(), "text/plain", text.into()),
            ("/repos/org/tool/commits/HEAD".into(), "text/plain", commit.clone()),
            (format!("/repos/org/tool/git/trees/{commit}?recursive=1"), "application/json", body.to_string()),
            (format!("/org/tool/{commit}/demo/SKILL.md"), "text/plain", text.into()),
        ]);
        let client = Client::builder().no_proxy().build().unwrap();
        let tree: Tree = serde_json::from_value(body).unwrap();
        let hash = tauri::async_runtime::block_on(remote_content_hash(
            &client, &data, &base, "org/tool", &tree, "demo",
        )).unwrap();
        assert_eq!(hash.len(), 64);
        assert_ne!(hash, old);
        let updated = tauri::async_runtime::block_on(apply_skill_update(
            home, &data, &client, &base, &base, "demo", &approval,
        )).unwrap();
        server.join().unwrap();
        assert_eq!(hash, updated);
        let current = protection::Current::load(home, "demo").unwrap();
        assert_eq!(current.tracked.hash, hash);
        current.rollback(home, &data, &current.revision()).unwrap();
        let lock: serde_json::Value = ai::read_json(&home.join(".agents"), ".skill-lock.json").unwrap();
        assert_eq!(lock["skills"]["demo"], record);
        fs::write(path.join("metadata.json"), "local-only").unwrap();
        let with_metadata = protection::Current::load(home, "demo").unwrap();
        let edit = protection::Approval { revision: with_metadata.revision(), confirm_modified: false };
        assert!(with_metadata.check_update(home, &edit).is_err());
        fs::remove_file(path.join("metadata.json")).unwrap();
        fs::write(path.join("SKILL.md"), "edited").unwrap();
        let current = protection::Current::load(home, "demo").unwrap();
        let edit = protection::Approval { revision: current.revision(), confirm_modified: false };
        assert!(current.check_update(home, &edit).is_err());
    }

    #[test]
    fn applies_lightweight_skill_update_and_preserves_lock_file() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let data_dir = temp.path().join("data");
        let skill_dir = home.join(".agents/skills/demo");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(skill_dir.join("SKILL.md"), "---\nname: demo\n---\nOld").unwrap();
        fs::write(skill_dir.join("stale.md"), "remove me").unwrap();
        fs::write(
            home.join(".agents/.skill-lock.json"),
            json!({
                "version": 3,
                "skills": {
                    "demo": {
                        "source": "org/tool",
                        "sourceType": "github",
                        "sourceUrl": "https://github.com/org/tool",
                        "skillPath": "skills/demo/SKILL.md",
                        "skillFolderHash": "old-tree-sha",
                        "installedAt": "2026-01-01T00:00:00.000Z"
                    },
                    "other": {
                        "source": "org/other",
                        "skillFolderHash": "keep"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let commit = "0123456789abcdef0123456789abcdef01234567";
        let tree_body = json!({
            "sha": "root-sha",
            "truncated": false,
            "tree": [
                {"path": "skills/demo", "type": "tree", "mode": "040000", "sha": "new-tree-sha"},
                {"path": "skills/demo/SKILL.md", "type": "blob", "mode": "100644", "sha": "b1"},
                {"path": "skills/demo/references/guide.md", "type": "blob", "mode": "100644", "sha": "b2"}
            ]
        })
        .to_string();

        let (base, server) = spawn_mock_github(vec![
            ("/repos/org/tool/commits/HEAD".into(), "text/plain", format!("{commit}\n")),
            (format!("/repos/org/tool/git/trees/{commit}?recursive=1"), "application/json", tree_body),
            (format!("/org/tool/{commit}/skills/demo/SKILL.md"), "text/plain", "---\nname: demo\n---\nNew".into()),
            (format!("/org/tool/{commit}/skills/demo/references/guide.md"), "text/plain", "# Guide".into()),
        ]);

        let client = Client::builder().no_proxy().build().unwrap();
        let before = protection::Current::load(&home, "demo").unwrap();
        let mut approval = protection::Approval { revision: before.revision(), confirm_modified: false };
        assert!(before.check_update(&home, &approval).is_err());
        approval.confirm_modified = true;
        let sha = tauri::async_runtime::block_on(apply_skill_update(
            &home, &data_dir, &client, &base, &base, "demo", &approval,
        ))
        .unwrap();
        server.join().unwrap();

        assert_eq!(sha, "new-tree-sha");
        assert_eq!(fs::read_to_string(skill_dir.join("SKILL.md")).unwrap(), "---\nname: demo\n---\nNew");
        assert_eq!(fs::read_to_string(skill_dir.join("references/guide.md")).unwrap(), "# Guide");
        assert!(!skill_dir.join("stale.md").exists());

        let lock: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(home.join(".agents/.skill-lock.json")).unwrap())
                .unwrap();
        assert_eq!(lock["skills"]["demo"]["skillFolderHash"], "new-tree-sha");
        assert_eq!(lock["skills"]["demo"]["commit"], commit);
        assert!(lock["skills"]["demo"]["updatedAt"].as_str().is_some());
        assert_eq!(lock["skills"]["other"]["skillFolderHash"], "keep");
        let updated = protection::Current::load(&home, "demo").unwrap();
        updated.rollback(&home, &data_dir, &updated.revision()).unwrap();
        assert_eq!(fs::read_to_string(skill_dir.join("stale.md")).unwrap(), "remove me");
        assert_eq!(fs::read_to_string(skill_dir.join("SKILL.md")).unwrap(), "---\nname: demo\n---\nOld");
        assert!(!skill_dir.join("references").exists());
        let restored: serde_json::Value = ai::read_json(&home.join(".agents"), ".skill-lock.json").unwrap();
        assert_eq!(restored["skills"]["demo"]["skillFolderHash"], "old-tree-sha");
        assert!(restored["skills"]["demo"].get("commit").is_none());
        assert!(restored["skills"]["demo"].get("updatedAt").is_none());
    }

    #[test]
    fn refuses_auto_update_when_local_or_upstream_is_complex() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let data_dir = temp.path().join("data");
        let local_complex = home.join(".agents/skills/local-complex");
        fs::create_dir_all(&local_complex).unwrap();
        fs::write(local_complex.join("SKILL.md"), "---\nname: local-complex\n---\nKeep").unwrap();
        fs::write(local_complex.join("requirements.txt"), "requests\n").unwrap();

        let remote_complex = home.join(".agents/skills/remote-complex");
        fs::create_dir_all(&remote_complex).unwrap();
        fs::write(remote_complex.join("SKILL.md"), "---\nname: remote-complex\n---\nKeep").unwrap();

        fs::write(
            home.join(".agents/.skill-lock.json"),
            json!({
                "skills": {
                    "local-complex": {
                        "source": "org/tool",
                        "sourceType": "github",
                        "skillPath": "skills/local-complex/SKILL.md",
                        "skillFolderHash": "old"
                    },
                    "remote-complex": {
                        "source": "org/tool",
                        "sourceType": "github",
                        "skillPath": "skills/remote-complex/SKILL.md",
                        "skillFolderHash": "old"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let client = Client::builder().no_proxy().build().unwrap();
        let err = tauri::async_runtime::block_on(apply_skill_update(
            &home, &data_dir, &client, "http://127.0.0.1:9", "http://127.0.0.1:9", "local-complex",
            &protection::Approval { revision: String::new(), confirm_modified: false },
        ))
        .unwrap_err();
        assert!(err.contains("requirements.txt"));
        assert_eq!(fs::read_to_string(local_complex.join("SKILL.md")).unwrap(), "---\nname: local-complex\n---\nKeep");

        let commit = "abcdef0123456789abcdef0123456789abcdef01";
        let tree_body = json!({
            "sha": "root",
            "truncated": false,
            "tree": [
                {"path": "skills/remote-complex", "type": "tree", "mode": "040000", "sha": "new"},
                {"path": "skills/remote-complex/SKILL.md", "type": "blob", "mode": "100644", "sha": "b1"},
                {"path": "skills/remote-complex/scripts", "type": "tree", "mode": "040000", "sha": "s1"},
                {"path": "skills/remote-complex/scripts/run.py", "type": "blob", "mode": "100644", "sha": "b2"}
            ]
        })
        .to_string();
        let (base, server) = spawn_mock_github(vec![
            ("/repos/org/tool/commits/HEAD".into(), "text/plain", commit.into()),
            (format!("/repos/org/tool/git/trees/{commit}?recursive=1"), "application/json", tree_body),
        ]);
        let err = tauri::async_runtime::block_on(apply_skill_update(
            &home, &data_dir, &client, &base, &base, "remote-complex",
            &protection::Approval {
                revision: protection::Current::load(&home, "remote-complex").unwrap().revision(),
                confirm_modified: true,
            },
        ))
        .unwrap_err();
        server.join().unwrap();
        assert!(err.contains("scripts/"));
        assert_eq!(fs::read_to_string(remote_complex.join("SKILL.md")).unwrap(), "---\nname: remote-complex\n---\nKeep");
    }
}
