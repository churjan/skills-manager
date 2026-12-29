//! Discover GitHub skills and pin previews and downloads to the same commit.
use super::{
    validate_name, validate_path, Asset, Github, Package, MAX_BYTES, MAX_DOCUMENT, MAX_FILES,
};
use crate::{inventory, network, repository, repository_search::lookup};
use reqwest::{redirect::Policy, Client, StatusCode, Url};
use serde::{de::DeserializeOwned, Deserialize};
use sha1::{Digest, Sha1};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tauri::async_runtime::spawn;

const API: &str = "https://api.github.com";
const RAW: &str = "https://raw.githubusercontent.com";
const MAX_TREE: usize = 8 * 1024 * 1024;
const PARALLEL: usize = 6;
const HELP: &str = "请输入 owner/repo、GitHub 仓库地址、skills.sh 技能链接或 npx skills add 命令";

pub(super) struct Discovery {
    pub(super) repo: String,
    pub(super) branches: Vec<String>,
    pub(super) branch: String,
    pub(super) pinned: bool,
    pub(super) skills: Vec<Remote>,
}

#[derive(Clone, Debug)]
pub(super) struct Remote {
    pub(super) name: String,
    pub(super) description: String,
    pub(super) repo: String,
    pub(super) path: String,
    pinned: Option<Arc<Snapshot>>,
    document: Option<Arc<str>>,
}

#[derive(Debug, Default)]
struct Source {
    repo: String,
    reference_path: Option<String>,
    selected: Vec<String>,
}

fn decoded(path: &str) -> Result<String, String> {
    let mut input = path.bytes();
    let mut out = Vec::new();
    while let Some(c) = input.next() {
        if c == b'%' {
            let mut digit = || (input.next()? as char).to_digit(16);
            out.push((digit().ok_or(HELP)? * 16 + digit().ok_or(HELP)?) as u8);
        } else {
            out.push(c);
        }
    }
    String::from_utf8(out).map_err(|_| HELP.into())
}

fn canonical(slug: &str) -> bool {
    let url = format!("https://github.com/{slug}");
    repository::github_url(&url).as_deref() == Some(url.as_str())
}

impl Source {
    fn parse(input: &str) -> Result<Self, String> {
        if input.len() > 4096 || input.contains(['\0', '\\', ';', '|', '\x60', '$', '\n', '\r']) {
            return Err(HELP.into());
        }
        // Parse a small subset of the CLI. Never invoke a shell or obey
        // destination/agent flags from pasted text.
        let tokens: Vec<_> = input
            .split_whitespace()
            .map(|s| s.trim_matches(['\'', '"']))
            .collect();
        let (raw, args) = match tokens.as_slice() {
            ["npx" | "npx.cmd", pkg, "add", raw, rest @ ..]
                if *pkg == "skills" || pkg.starts_with("skills@") =>
            {
                (*raw, rest)
            }
            [raw] => (*raw, &[][..]),
            _ => return Err(HELP.into()),
        };
        let mut source = Self::default();
        let mut option = "";
        for &word in args {
            match word {
                "--skill" | "-s" => option = "skill",
                "--agent" | "-a" => option = "agent",
                "-g" | "--global" | "-y" | "--yes" | "--copy" | "--all" => option = "",
                word if word.starts_with("--skill=") => source.selected.push(word[8..].to_owned()),
                word if word.starts_with('-') => return Err(format!("不支持的安装参数：{word}")),
                _ if option == "skill" => source.selected.push(word.to_owned()),
                _ if option == "agent" => (),
                _ => return Err(HELP.into()),
            }
        }
        if args.last().is_some_and(|v| matches!(*v, "--skill" | "-s")) {
            return Err("请填写 --skill 后的技能名".into());
        }
        let raw = raw.trim_end_matches('/');
        if raw.contains("://")
            || raw.trim_start_matches("www.").starts_with("github.com/")
            || raw.trim_start_matches("www.").starts_with("skills.sh/")
        {
            let url = if raw.contains("://") {
                Url::parse(raw)
            } else {
                Url::parse(&format!("https://{raw}"))
            }
            .map_err(|_| HELP)?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
                || url.port().is_some()
            {
                return Err(HELP.into());
            }
            let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
            match (url.host_str(), parts.as_slice()) {
                (Some("skills.sh" | "www.skills.sh"), [owner, repo, skill]) => {
                    source.repo = format!("{owner}/{repo}");
                    source.selected.push(decoded(skill)?);
                }
                (Some("github.com" | "www.github.com"), [owner, repo, rest @ ..]) => {
                    source.repo = format!("{owner}/{}", repo.trim_end_matches(".git"));
                    match rest {
                        [] => (),
                        ["tree" | "blob", tail @ ..] if !tail.is_empty() => {
                            let path = decoded(&tail.join("/"))?;
                            validate_path(&path)?;
                            source.reference_path = Some(path);
                        }
                        _ => return Err(HELP.into()),
                    }
                }
                _ => return Err(HELP.into()),
            }
        } else {
            let slug = raw.strip_prefix("git@github.com:").unwrap_or(raw);
            let repo = if let Some((slug, skill)) = slug.split_once('@') {
                source.selected.push(skill.to_owned());
                slug
            } else {
                slug
            };
            source.repo = repo.trim_end_matches(".git").to_owned();
        }
        if !canonical(&source.repo) {
            return Err(HELP.into());
        }
        source.selected.retain(|name| name != "*");
        for name in &source.selected {
            validate_name(name)?;
        }
        Ok(source)
    }

    fn split_reference<'a>(&'a self, branches: &[String]) -> Option<(&'a str, &'a str)> {
        let path = self.reference_path.as_deref()?;
        // A slash can be part of the branch name. Match a whole branch first.
        let length = branches
            .iter()
            .filter(|b| {
                path.strip_prefix(b.as_str())
                    .is_some_and(|s| s.is_empty() || s.starts_with('/'))
            })
            .map(String::len)
            .max()
            .unwrap_or_else(|| path.find('/').unwrap_or(path.len()));
        let (branch, tail) = path.split_at(length);
        let path = tail.trim_start_matches('/');
        let folder = match path {
            "SKILL.md" => "",
            _ => path.strip_suffix("/SKILL.md").unwrap_or(path),
        };
        Some((branch, folder))
    }
}

async fn client() -> Result<Client, String> {
    network::client_builder()
        .await?
        .user_agent("SkillsManager")
        .timeout(Duration::from_secs(20))
        .redirect(Policy::none())
        .build()
        .map_err(|_| "无法创建网络连接".into())
}

async fn bytes(client: &Client, url: Url, limit: usize) -> Result<Vec<u8>, String> {
    let site = url.host_str().unwrap_or("GitHub").to_owned();
    let network_error = |_| format!("无法连接 {site}，请检查网络或代理设置");
    // A stale keep-alive or proxy connection can drop before the response.
    // Retry this idempotent GET once, never a rate limit or a timeout.
    let request = || client.get(url.clone()).send();
    let response = match request().await {
        Err(error) if !error.is_timeout() && (error.is_connect() || error.is_request()) => {
            request().await
        }
        response => response,
    }
    .map_err(network_error)?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err(format!(
            "{site} 未找到仓库、分支或文件，请确认地址和访问权限"
        ));
    }
    let status = response.status();
    let mut response = lookup::checked(response).map_err(|err| match err {
        lookup::SearchError::RateLimited(retry) => format!(
            "{site} 请求受限，请在 {} 分钟后重试",
            retry.saturating_sub(lookup::now()).div_ceil(60).max(1)
        ),
        _ => format!("{site} 请求失败（{status}）"),
    })?;
    if !status.is_success() {
        return Err(format!("{site} 返回重定向，请使用最新的仓库地址"));
    }
    let large = "远程文件超过大小限制";
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(large.into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if data.len() + chunk.len() > limit {
            return Err(large.into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

async fn json<T: DeserializeOwned>(client: &Client, url: &str, limit: usize) -> Result<T, String> {
    let url = Url::parse(url).map_err(|_| HELP)?;
    let data = bytes(client, url, limit).await?;
    serde_json::from_slice(&data).map_err(|_| "无法读取远端返回的数据".into())
}

#[derive(Deserialize)]
struct Search {
    skills: Vec<Hit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit {
    source: String,
    skill_id: String,
    name: Option<String>,
    description: Option<String>,
    installs: Option<u64>,
}

fn search_results(result: Search) -> Vec<Remote> {
    let mut seen = HashSet::new();
    result
        .skills
        .into_iter()
        .filter_map(|hit| {
            let name = hit
                .name
                .filter(|n| validate_name(n).is_ok())
                .unwrap_or_else(|| hit.skill_id.clone());
            if !canonical(&hit.source)
                || validate_name(&hit.skill_id).is_err()
                || !seen.insert((hit.source.to_lowercase(), hit.skill_id.to_lowercase()))
            {
                return None;
            }
            let description = hit
                .description
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    hit.installs
                        .map(|n| format!("{n} 次安装"))
                        .unwrap_or_default()
                });
            Some(Remote {
                name,
                description,
                repo: hit.source,
                path: hit.skill_id,
                pinned: None,
                document: None,
            })
        })
        .take(20)
        .collect()
}

pub(super) async fn search(query: &str) -> Result<Vec<Remote>, String> {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 100 {
        return Err("请输入 1 到 100 个字符的技能名称".into());
    }
    let mut url = Url::parse("https://skills.sh/api/search").unwrap();
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("limit", "20");
    Ok(search_results(
        json(&client().await?, url.as_str(), 512 * 1024).await?,
    ))
}

#[derive(Deserialize)]
struct Repository {
    default_branch: String,
}
#[derive(Deserialize)]
struct Commit {
    sha: String,
}
#[derive(Deserialize)]
struct Branch {
    name: String,
    commit: Commit,
}
#[derive(Debug, Deserialize)]
struct Tree {
    sha: String,
    truncated: bool,
    tree: Vec<Entry>,
}
#[derive(Debug, Clone, Deserialize)]
struct Entry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    mode: String,
    sha: String,
    size: Option<usize>,
}

fn valid_id(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug)]
struct Snapshot {
    repo: String,
    branch: Option<String>,
    commit: String,
    tree: Tree,
}

impl Snapshot {
    async fn fetch(
        client: &Client,
        repo: &str,
        branch: Option<String>,
        commit: String,
    ) -> Result<Arc<Self>, String> {
        if !canonical(repo) || !valid_id(&commit) {
            return Err("仓库或提交标识无效".into());
        }
        let url = format!("{API}/repos/{repo}/git/trees/{commit}?recursive=1");
        let tree: Tree = json(client, &url, MAX_TREE).await?;
        if tree.truncated || !valid_id(&tree.sha) {
            return Err("仓库目录树不完整，请改用本地导入".into());
        }
        Ok(Arc::new(Self {
            repo: repo.to_owned(),
            branch,
            commit,
            tree,
        }))
    }

    fn candidates(&self, filter: &str) -> Vec<&Entry> {
        self.tree
            .tree
            .iter()
            .filter(|entry| {
                let Some(folder) = entry.folder() else {
                    return false;
                };
                (filter.is_empty()
                    || folder == filter
                    || folder
                        .strip_prefix(filter)
                        .is_some_and(|s| s.starts_with('/')))
                    && !folder
                        .split('/')
                        .any(|part| matches!(part, ".git" | "node_modules" | "__pycache__"))
                    && entry.regular()
                    && entry.size.is_some_and(|n| n > 0 && n <= MAX_DOCUMENT)
            })
            .collect()
    }

    fn plan(&self, folder: &str) -> Result<(Github, Vec<&Entry>), String> {
        if !folder.is_empty() {
            validate_path(folder)?;
        }
        let tree = if folder.is_empty() {
            &self.tree.sha
        } else {
            &self
                .tree
                .tree
                .iter()
                .find(|e| e.path == folder && e.kind == "tree" && valid_id(&e.sha))
                .ok_or("找不到技能所在的目录")?
                .sha
        };
        let mut total = 0usize;
        let mut files = Vec::new();
        let mut names = HashSet::new();
        let mut manifest = false;
        for entry in &self.tree.tree {
            let Some(relative) = entry.relative(folder) else {
                continue;
            };
            validate_path(relative)?;
            if entry.kind == "tree" && entry.mode == "040000" {
                continue;
            }
            if !entry.regular() || !names.insert(relative.to_lowercase()) {
                return Err(format!("目录包含链接、子模块或冲突文件：{relative}"));
            }
            let size = entry.size.ok_or("仓库未提供文件大小")?;
            if relative == "SKILL.md" {
                if size == 0 || size > MAX_DOCUMENT {
                    return Err("SKILL.md 为空或超过 2 MiB".into());
                }
                manifest = true;
            }
            total = total.saturating_add(size);
            if files.len() >= MAX_FILES || total > MAX_BYTES {
                return Err(format!(
                    "技能超过 {MAX_FILES} 个文件或 {} MiB 限制",
                    MAX_BYTES / 1024 / 1024
                ));
            }
            files.push(entry);
        }
        if !manifest {
            return Err("缺少 SKILL.md".into());
        }
        Ok((
            Github {
                repo: self.repo.clone(),
                folder: folder.into(),
                commit: self.commit.clone(),
                tree: tree.clone(),
                branch: self.branch.clone(),
            },
            files,
        ))
    }
}

impl Entry {
    fn regular(&self) -> bool {
        self.kind == "blob"
            && matches!(self.mode.as_str(), "100644" | "100755")
            && valid_id(&self.sha)
    }
    fn relative(&self, folder: &str) -> Option<&str> {
        if folder.is_empty() {
            Some(&self.path)
        } else {
            self.path.strip_prefix(folder)?.strip_prefix('/')
        }
    }
    fn folder(&self) -> Option<&str> {
        if self.path == "SKILL.md" {
            Some("")
        } else {
            self.path.strip_suffix("/SKILL.md")
        }
    }
    fn directory_name(&self, repo: &str) -> String {
        let folder = self.folder().unwrap_or_default();
        let base = if folder.is_empty() { repo } else { folder };
        base.rsplit('/').next().unwrap_or(base).to_owned()
    }
}

fn blob_id(data: &[u8]) -> String {
    let mut sha = Sha1::new();
    sha.update(format!("blob {}\0", data.len()));
    sha.update(data);
    format!("{:x}", sha.finalize())
}

// Construct raw URLs from the pinned commit, never from a remote index URL.
async fn download(client: &Client, snapshot: &Snapshot, entry: &Entry) -> Result<Vec<u8>, String> {
    let mut url = Url::parse(RAW).unwrap();
    url.path_segments_mut()
        .unwrap()
        .extend(snapshot.repo.split('/'))
        .push(&snapshot.commit)
        .extend(entry.path.split('/'));
    let expected = entry.size.ok_or("仓库文件缺少大小信息")?;
    let data = bytes(client, url, expected).await?;
    if data.len() != expected || blob_id(&data) != entry.sha {
        return Err(format!("文件内容与所选提交不符：{}", entry.path));
    }
    Ok(data)
}

async fn batch(
    client: &Client,
    snapshot: &Arc<Snapshot>,
    paths: &[&Entry],
) -> Vec<Result<Vec<u8>, String>> {
    debug_assert!(paths.len() <= PARALLEL);
    let tasks: Vec<_> = paths
        .iter()
        .map(|&entry| {
            let client = client.clone();
            let snapshot = snapshot.clone();
            let entry = entry.clone();
            spawn(async move { download(&client, &snapshot, &entry).await })
        })
        .collect();
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.unwrap_or_else(|_| Err("下载任务中断".into())));
    }
    results
}

fn matches(remote: &Remote, selector: &str) -> bool {
    remote.name.eq_ignore_ascii_case(selector)
        || remote
            .path
            .rsplit('/')
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(selector))
}

fn prioritize(
    candidates: &mut Vec<&Entry>,
    repo: &str,
    selectors: &[String],
) -> Result<(), String> {
    if selectors.is_empty() {
        return Ok(());
    }
    // The index normally gives an exact folder name. Vercel commonly prefixes
    // the skill id with its organization, e.g. vercel-react-best-practices.
    let mut preferred = HashSet::new();
    let mut unresolved = false;
    for selector in selectors {
        let mut exact = Vec::new();
        let mut suffix = Vec::new();
        for entry in candidates.iter() {
            let name = entry.directory_name(repo);
            if selector.eq_ignore_ascii_case(&name) {
                exact.push(entry.path.as_str());
            } else if selector.ends_with(&format!("-{name}")) {
                suffix.push(entry.path.as_str());
            }
        }
        let names = if exact.is_empty() { suffix } else { exact };
        if names.is_empty() {
            unresolved = true;
        }
        preferred.extend(names);
    }
    if preferred.len() > 100 {
        return Err("匹配的技能太多，请指定 GitHub 子目录".into());
    }
    if unresolved {
        candidates.sort_by_key(|e| !preferred.contains(e.path.as_str()));
        candidates.truncate(preferred.len() + PARALLEL);
    } else {
        candidates.retain(|e| preferred.contains(e.path.as_str()));
    }
    Ok(())
}

// Small repositories get descriptions immediately. Large collections use folder
// names until preview, so opening a repository never issues hundreds of requests.
async fn list(
    client: &Client,
    snapshot: Arc<Snapshot>,
    folder: &str,
    selectors: &[String],
) -> Result<Vec<Remote>, String> {
    let mut candidates = snapshot.candidates(folder);
    prioritize(&mut candidates, &snapshot.repo, selectors)?;
    let mut remaining = MAX_BYTES;
    let mut eager = 0;
    for entry in candidates.iter().take(36) {
        let Some(next) = remaining.checked_sub(entry.size.unwrap_or_default()) else {
            break;
        };
        remaining = next;
        eager += 1;
    }
    let mut skills = Vec::new();
    for chunk in candidates[..eager].chunks(PARALLEL) {
        for (&entry, result) in chunk.iter().zip(batch(client, &snapshot, chunk).await) {
            let result = result.and_then(|v| {
                String::from_utf8(v).map_err(|_| "SKILL.md 不是有效的 UTF-8 文本".to_owned())
            });
            // If a single target was requested, do not conceal network errors
            // behind a speculative folder name (which can differ from name).
            let document = if candidates.len() == 1 {
                Some(result?)
            } else {
                result.ok()
            };
            if let Some(skill) = Remote::from_entry(&snapshot, entry, document) {
                skills.push(skill)
            }
        }
    }
    for &entry in &candidates[eager..] {
        if let Some(skill) = Remote::from_entry(&snapshot, entry, None) {
            skills.push(skill)
        }
    }
    if !selectors.is_empty() {
        for selector in selectors {
            if !skills.iter().any(|s| matches(s, selector)) {
                return Err(format!(
                    "在仓库中找不到技能 {selector}，请检查技能名或直接输入技能目录链接"
                ));
            }
        }
        skills.retain(|s| selectors.iter().any(|name| matches(s, name)));
    }
    if skills.is_empty() {
        return Err("没有找到可安装的 SKILL.md 文件".into());
    }
    Ok(skills)
}

async fn commit_for(client: &Client, repo: &str, reference: &str) -> Result<String, String> {
    if reference.is_empty()
        || reference.len() > 255
        || reference.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return Err("无效的仓库分支".into());
    }
    let mut url = Url::parse(&format!("{API}/repos/{repo}/commits")).map_err(|_| HELP)?;
    url.path_segments_mut().unwrap().push(reference);
    let commit: Commit = json(client, url.as_str(), MAX_TREE).await?;
    Ok(commit.sha)
}

pub(super) async fn discover(input: &str, branch: Option<&str>) -> Result<Discovery, String> {
    let source = Source::parse(input)?;
    let repo = &source.repo;
    let client = client().await?;
    let repo_url = format!("{API}/repos/{repo}");
    let info: Repository = json(&client, &repo_url, 512 * 1024).await?;
    let refs: Vec<Branch> = json(
        &client,
        &format!("{repo_url}/branches?per_page=100"),
        MAX_DOCUMENT,
    )
    .await?;
    let mut branches: Vec<_> = refs.iter().map(|b| b.name.clone()).collect();
    if !branches.contains(&info.default_branch) {
        branches.insert(0, info.default_branch.clone())
    }
    let (reference, folder) = source
        .split_reference(&branches)
        .unwrap_or((&info.default_branch, ""));
    let branch = branch
        .filter(|s| !s.is_empty())
        .unwrap_or(reference)
        .to_owned();
    let commit = if let Some(entry) = refs.iter().find(|b| b.name == branch) {
        entry.commit.sha.clone()
    } else {
        if !branches.contains(&branch) {
            branches.push(branch.clone());
        }
        commit_for(&client, repo, &branch).await?
    };
    let tracking = (branch != info.default_branch).then(|| branch.clone());
    let pinned = tracking.is_some();
    let snapshot = Snapshot::fetch(&client, repo, tracking, commit).await?;
    let skills = list(&client, snapshot, folder, &source.selected).await?;
    Ok(Discovery {
        repo: source.repo,
        branch,
        pinned,
        branches,
        skills,
    })
}

impl Remote {
    fn from_entry(
        snapshot: &Arc<Snapshot>,
        entry: &Entry,
        document: Option<String>,
    ) -> Option<Self> {
        let path = entry.folder()?.to_owned();
        if !path.is_empty() {
            validate_path(&path).ok()?;
        }
        let (name, description, _, _) =
            inventory::document(document.as_deref().unwrap_or_default());
        let name = name
            .filter(|name| validate_name(name).is_ok())
            .unwrap_or_else(|| entry.directory_name(&snapshot.repo));
        validate_name(&name).ok()?;
        Some(Self {
            name,
            description: if description.trim().is_empty() {
                entry.path.clone()
            } else {
                description.chars().take(600).collect()
            },
            repo: snapshot.repo.clone(),
            path,
            pinned: Some(snapshot.clone()),
            document: document.map(Arc::from),
        })
    }

    async fn resolve(&mut self, client: &Client) -> Result<(), String> {
        if self.pinned.is_some() {
            return Ok(());
        }
        let commit = commit_for(client, &self.repo, "HEAD").await?;
        let snapshot = Snapshot::fetch(client, &self.repo, None, commit).await?;
        let mut candidates = list(client, snapshot, "", std::slice::from_ref(&self.path)).await?;
        if candidates.len() != 1 {
            return Err("仓库有多个同名技能，请通过 GitHub 仓库选择具体目录".into());
        }
        let candidate = candidates.remove(0);
        if candidate.name != self.name && !candidate.name.eq_ignore_ascii_case(&self.path) {
            return Err(format!(
                "搜索结果与仓库中的技能名 {} 不一致，请直接从 GitHub 仓库安装",
                candidate.name
            ));
        }
        self.pinned = candidate.pinned;
        self.path = candidate.path;
        self.document = candidate.document;
        Ok(())
    }

    pub(super) async fn preview(&mut self) -> Result<String, String> {
        if let Some(body) = &self.document {
            return Ok(body.to_string());
        }
        let client = client().await?;
        self.resolve(&client).await?;
        if let Some(body) = &self.document {
            return Ok(body.to_string());
        }
        let snapshot = self.pinned.as_ref().ok_or("无法定位技能版本")?;
        let entry = snapshot
            .candidates(&self.path)
            .into_iter()
            .find(|e| e.folder() == Some(&self.path))
            .ok_or("找不到 SKILL.md")?;
        let body = String::from_utf8(download(&client, snapshot, entry).await?)
            .map_err(|_| "SKILL.md 不是有效的 UTF-8 文本")?;
        self.document = Some(Arc::from(body.as_str()));
        Ok(body)
    }

    pub(super) async fn prepare(&mut self) -> Result<Package, String> {
        let client = client().await?;
        self.resolve(&client).await?;
        let snapshot = self.pinned.as_ref().ok_or("无法定位技能版本")?;
        let (source, mut entries) = snapshot.plan(&self.path)?;
        let mut files = Vec::with_capacity(entries.len());
        if let Some(text) = &self.document {
            let index = entries
                .iter()
                .position(|e| e.folder() == Some(&self.path))
                .ok_or("找不到 SKILL.md")?;
            let entry = entries.remove(index);
            files.push(Asset {
                path: "SKILL.md".into(),
                bytes: text.as_bytes().to_vec(),
                executable: entry.mode == "100755",
            });
        }
        for chunk in entries.chunks(PARALLEL) {
            for (entry, result) in chunk.iter().zip(batch(&client, snapshot, chunk).await) {
                let path = entry.relative(&self.path).ok_or("技能路径不匹配")?;
                files.push(Asset {
                    path: path.into(),
                    bytes: result?,
                    executable: entry.mode == "100755",
                });
            }
        }
        Ok(Package {
            name: self.name.clone(),
            files,
            source: Some(source),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_urls_commands_and_indexes() {
        for raw in [
            "team/repo",
            "https://github.com/team/repo.git/",
            "git@github.com:team/repo.git",
            "github.com/team/repo",
        ] {
            assert_eq!(Source::parse(raw).unwrap().repo, "team/repo")
        }
        for raw in [
            "team/repo@demo",
            "https://skills.sh/team/repo/demo",
            "npx skills add team/repo --skill demo",
            "npx.cmd skills@latest add https://github.com/team/repo --skill=demo -g -a codex -y",
        ] {
            let parsed = Source::parse(raw).unwrap();
            assert_eq!(parsed.repo, "team/repo");
            assert_eq!(parsed.selected, ["demo"]);
        }
        let parsed = Source::parse(
            "npx skills add team/repo -s 'one' two --agent claude-code --skill three",
        )
        .unwrap();
        assert_eq!(parsed.selected, ["one", "two", "three"]);
        let source = Source::parse(
            "https://github.com/team/repo/blob/v2/beta/skills/my%20demo/SKILL.md?plain=1",
        )
        .unwrap();
        assert_eq!(
            source.split_reference(&["v2".into(), "v2/beta".into()]),
            Some(("v2/beta", "skills/my demo"))
        );
    }

    #[test]
    fn rejects_unsupported_or_unsafe_sources() {
        for raw in [
            "npx skills add team/repo && bad",
            "https://example.org/team/repo",
            "https://a:secret@github.com/team/repo",
            "https://github.com/org/repo/issues/1",
            "npx skills add team/repo --dest C:/users",
            "npx skills add team/repo --skill ../file",
            "file:///a/b",
            "team/repo/extra",
            "npx skills add team/repo; anything",
            "https://github.com/team/repo/tree/ref/%5cfile",
        ] {
            assert!(Source::parse(raw).is_err(), "{raw}")
        }
    }

    #[test]
    fn index_preserves_order_but_drops_duplicates_and_invalid_sources() {
        let result = serde_json::from_str(
            r#"{"skills":[
            {"name":"demo","source":"org/sample","skillId":"demo","installs":123},
            {"source":"org/sample","skillId":"demo"},
            {"source":"org/sample","skillId":"../bad"},
            {"source":"org/sample/other","skillId":"demo"},
            {"source":"org/docs","skillId":"pdf","description":"创建 PDF"}
        ]}"#,
        )
        .unwrap();
        let skills = search_results(result);
        assert_eq!(skills.len(), 2);
        assert_eq!(skills[0].description, "123 次安装");
        assert_eq!(skills[1].description, "创建 PDF");
        assert!(skills[0].pinned.is_none());
    }

    fn entry(path: &str, mode: &str) -> Entry {
        Entry {
            path: path.to_owned(),
            sha: "a".repeat(40),
            mode: mode.into(),
            kind: if mode == "040000" { "tree" } else { "blob" }.into(),
            size: Some(12),
        }
    }

    fn example() -> Snapshot {
        Snapshot {
            repo: "team/skills".into(),
            commit: "b".repeat(40),
            branch: Some("test".into()),
            tree: Tree {
                sha: "c".repeat(40),
                truncated: false,
                tree: vec![
                    entry("SKILL.md", "100644"),
                    entry("tools/demo", "040000"),
                    entry("tools/demo/SKILL.md", "100644"),
                    entry("tools/demo/scripts/a.sh", "100755"),
                    entry("tools/demo-2/SKILL.md", "100644"),
                    entry("tools/demo-2/link", "120000"),
                ],
            },
        }
    }

    #[test]
    fn selectors_skip_unrelated_documents_without_hiding_duplicates() {
        let mut snapshot = example();
        snapshot
            .tree
            .tree
            .push(entry("other/demo/SKILL.md", "100644"));
        let mut files = snapshot.candidates("");
        prioritize(&mut files, &snapshot.repo, &["demo".into()]).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.path.ends_with("/demo/SKILL.md")));
        let mut files = snapshot.candidates("");
        prioritize(&mut files, &snapshot.repo, &["vercel-demo-2".into()]).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "tools/demo-2/SKILL.md");
    }

    #[test]
    fn selector_fallback_has_a_fixed_network_budget() {
        let mut snapshot = example();
        for i in 0..100 {
            snapshot
                .tree
                .tree
                .push(entry(&format!("skills/{i}/SKILL.md"), "100644"));
        }
        let mut files = snapshot.candidates("");
        prioritize(&mut files, &snapshot.repo, &["other".into(), "97".into()]).unwrap();
        assert_eq!(files.len(), PARALLEL + 1);
        assert_eq!(files[0].path, "skills/97/SKILL.md");
    }

    #[test]
    fn snapshot_scopes_asset_paths_and_tracked_tree() {
        let snapshot = Arc::new(example());
        let candidates = snapshot.candidates("tools/demo");
        assert_eq!(candidates.len(), 1);
        let text = "---\nname: declared\ndescription: 演示技能\n---\n# 示例\n";
        let remote = Remote::from_entry(&snapshot, candidates[0], Some(text.to_string())).unwrap();
        assert_eq!(remote.name, "declared");
        assert_eq!(remote.description, "演示技能");
        let (record, files) = snapshot.plan(&remote.path).unwrap();
        assert_eq!(record.tree, "a".repeat(40));
        assert_eq!(record.commit, "b".repeat(40));
        assert_eq!(record.branch.as_deref(), Some("test"));
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].relative(&remote.path), Some("scripts/a.sh"));
        assert_eq!(
            blob_id("你好\n".as_bytes()),
            "e6076a05b53658ebd812398523da7f38fc552aa1"
        );
    }

    #[test]
    fn refuses_links_submodules_oversize_and_invalid_paths() {
        let mut snapshot = example();
        assert!(snapshot.plan("tools/demo-2").is_err());
        assert!(snapshot.plan("").is_err());
        snapshot.tree.tree.pop();
        assert_eq!(snapshot.plan("").unwrap().0.tree, snapshot.tree.sha);
        for (path, mode) in [
            ("tools/demo/submodule", "160000"),
            ("tools/demo/../bad", "100644"),
            ("tools/demo/skill.md", "100644"),
        ] {
            snapshot.tree.tree.push(entry(path, mode));
            assert!(snapshot.plan("tools/demo").is_err());
            snapshot.tree.tree.pop();
        }
        snapshot.tree.tree[3].size = Some(MAX_BYTES);
        assert!(snapshot.plan("tools/demo").is_err());
    }

    #[test]
    #[ignore = "requires skills.sh and GitHub; writes only to a temporary home"]
    fn live_remote_install_preview() {
        tauri::async_runtime::block_on(async {
            let skills = search("web-design-guidelines").await.unwrap();
            let mut skill = skills
                .into_iter()
                .find(|r| r.repo == "vercel-labs/agent-skills" && r.name == "web-design-guidelines")
                .unwrap();
            let text = skill.preview().await.unwrap();
            assert!(!text.is_empty());
            let pkg = skill.prepare().await.unwrap();
            assert_eq!(
                pkg.files
                    .iter()
                    .find(|f| f.path == "SKILL.md")
                    .unwrap()
                    .bytes,
                text.as_bytes()
            );
            assert!(pkg.source.is_some());
            let temp = tempfile::tempdir().unwrap();
            let home = temp.path();
            let name = &pkg.name;
            std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
            super::super::write::install(
                home,
                home,
                std::slice::from_ref(&pkg),
                &[".claude".into()],
            )
            .unwrap();
            let saved = home.join(".claude/skills").join(name).join("SKILL.md");
            assert_eq!(inventory::read_document(&saved).unwrap(), text);
            let record = crate::repository::installed(home);
            let tracked = record[name].tracked.as_ref().unwrap();
            assert_eq!(tracked.hash, pkg.source.as_ref().unwrap().tree);
            assert_eq!(tracked.repo, "vercel-labs/agent-skills");
            let mut listing = discover(
                "npx skills add vercel-labs/agent-skills --skill vercel-react-best-practices",
                None,
            )
            .await
            .unwrap();
            assert_eq!(listing.skills.len(), 1);
            let remote = &mut listing.skills[0];
            assert_eq!(remote.name, "vercel-react-best-practices");
            assert!(!remote.preview().await.unwrap().is_empty());
            println!("{} / {} / {}", listing.repo, listing.branch, remote.path);
        });
    }
}
