use super::{object, scan_tree, Current, CHANGED};
use crate::{
    ai, repository::Tracked,
    repository_search::{self, lookup, updates::{map_search_error, validate_relative_path, Tree}},
    Session,
};
use reqwest::{header::ACCEPT, Client};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path, sync::Arc};

const MAX_PREVIEW: usize = 512 * 1024;
const API: &str = "https://api.github.com";

#[derive(Default)]
struct File {
    mode: String,
    sha: String,
    bytes: Option<Vec<u8>>,
    normalized: Option<String>,
}

type Files = BTreeMap<String, File>;

struct Change {
    before: Option<File>,
    after: Option<File>,
}

// Only one comparison is held, tied to the same revision as the update button.
// A preview request can select a row, never a disk path or arbitrary Git object.
pub(crate) struct Comparison {
    revision: String,
    repo: String,
    changes: BTreeMap<String, Change>,
}

#[derive(Default)]
pub(crate) struct Viewer {
    requested: String,
    current: Option<Arc<Comparison>>,
}

#[derive(Serialize)]
pub struct Row {
    path: String,
    kind: &'static str,
}

#[derive(Serialize)]
pub struct Preview {
    before: String,
    after: String,
    notice: String,
}

fn blob_id(bytes: &[u8]) -> String {
    object("blob", bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn collect<'a>(files: &'a mut Files)
    -> impl FnMut(&Path, &str, Vec<u8>, Option<String>) + 'a
{
    move |file, mode, bytes, normalized| {
        let mut path = file
            .to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if mode == "40000" {
            path.push('/');
        }
        files.insert(path, File {
            mode: mode.into(), sha: blob_id(&bytes), bytes: Some(bytes), normalized,
        });
    }
}

fn cached(home: &Path, tracked: &Tracked) -> Option<Files> {
    // Reject links and traversal in every component of the optional checkout.
    let mut root = home.to_owned();
    let folders = tracked.folder.split('/').filter(|_| !tracked.folder.is_empty());
    for part in [".cache"].into_iter().chain(tracked.repo.split('/')).chain(folders) {
        if part.is_empty() || matches!(part, "." | "..") || part.contains(['\\', ':'])
            || !super::real_directory(&root.join(part)).ok()? {
            return None;
        }
        root.push(part);
    }
    let mut files = Files::new();
    let ids = scan_tree(&root, Some(tracked), &mut collect(&mut files)).ok()?;
    ids.matches(&tracked.hash).then_some(files)
}

fn valid_id(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn fetch(client: &Client, api: &str, repo: &str, kind: &str, id: &str, data: &Path)
    -> Result<Vec<u8>, String>
{
    if !valid_id(id) {
        return Err("安装记录缺少有效的 Git 版本，无法对比".into());
    }
    if lookup::load(data)?.rate_limit_until > lookup::now() {
        return Err("GitHub API 请求受限，请稍后再试".into());
    }
    let tree = kind == "trees";
    let query = if tree { "?recursive=1" } else { "" };
    let mut req = client.get(format!("{api}/repos/{repo}/git/{kind}/{id}{query}"));
    if !tree {
        req = req.header(ACCEPT, "application/vnd.github.raw+json");
    }
    let error = |e| map_search_error(data, e);
    let response = req.send().await.map_err(|e| error(e.into()))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("GitHub 上找不到安装时的版本，无法对比".into());
    }
    let mut response = lookup::checked(response).map_err(error)?;
    let mut bytes = Vec::new();
    let limit = if tree { 2 * 1024 * 1024 } else { MAX_PREVIEW };
    while let Some(chunk) = response.chunk().await.map_err(|e| error(e.into()))? {
        if bytes.len() + chunk.len() > limit {
            return Err(if tree { "安装版本的目录过大，无法对比" } else { "文件超过 512 KiB，无法预览" }.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn installed(client: &Client, api: &str, tracked: &Tracked, data: &Path) -> Result<Files, String> {
    let bytes = fetch(client, api, &tracked.repo, "trees", &tracked.hash, data).await?;
    let tree: Tree = serde_json::from_slice(&bytes).map_err(|_| "无法读取安装版本的文件列表")?;
    if tree.sha != tracked.hash || tree.truncated || tree.tree.len() > 2048 {
        return Err("无法验证安装版本的完整文件列表".into());
    }
    let mut files = Files::new();
    for entry in tree.tree {
        if entry.kind == "tree" {
            continue;
        }
        validate_relative_path(&entry.path)?;
        if super::system_file(entry.path.rsplit('/').next().unwrap_or_default()) {
            continue;
        }
        if entry.kind != "blob" || !valid_id(&entry.sha) || !matches!(entry.mode.as_str(), "100644" | "100755") {
            return Err("安装版本包含无法对比的特殊文件".into());
        }
        files.insert(entry.path, File { mode: entry.mode, sha: entry.sha, ..File::default() });
    }
    Ok(files)
}

fn compare(mut before: Files, after: Files, app_install: bool) -> BTreeMap<String, Change> {
    let mut changes = BTreeMap::new();
    for (path, mut local) in after {
        let mut old = before.remove(&path);
        if let Some(file) = &mut old {
            // The in-app downloader writes ordinary files, including for Git executables.
            if app_install && file.mode == "100755" {
                file.mode = "100644".into();
            }
            if local.sha != file.sha {
                if let Some(text) = local.normalized.take() {
                    local.sha = blob_id(text.as_bytes());
                    local.bytes = Some(text.into_bytes());
                }
            }
            if file.mode == local.mode && file.sha == local.sha {
                continue;
            }
        }
        local.normalized = None;
        changes.insert(path, Change { before: old, after: Some(local) });
    }
    for (path, file) in before {
        changes.insert(path, Change { before: Some(file), after: None });
    }
    changes
}

impl Comparison {
    fn rows(&self) -> Vec<Row> {
        self.changes.iter().map(|(path, change)| Row {
            path: path.clone(),
            kind: if change.before.is_none() { "added" }
                else if change.after.is_none() { "deleted" } else { "modified" },
        }).collect()
    }
}

fn snapshot(home: &Path, name: &str, revision: &str) -> Result<(Tracked, bool, Files, Option<Files>), String> {
    let mut files = Files::new();
    let current = Current::load_with(home, name, &mut collect(&mut files))?;
    if current.revision() != revision {
        return Err(CHANGED.into());
    }
    let app_install = current.backup(home)?.is_some() || current.local_baseline().is_some();
    let base = cached(home, &current.tracked);
    Ok((current.tracked, app_install, files, base))
}

#[tauri::command]
pub async fn list_local_changes(
    name: String, revision: String, session: tauri::State<'_, Session>,
) -> Result<Vec<Row>, String> {
    session.comparison.lock().map_err(|e| e.to_string())?.requested = revision.clone();
    let rev = revision.clone();
    let (tracked, app_install, local, cache) = tauri::async_runtime::spawn_blocking(move || {
        let home = dirs::home_dir().ok_or("无法定位用户目录")?;
        snapshot(&home, &name, &rev)
    }).await.map_err(|e| e.to_string())??;
    let base = match cache {
        Some(files) => files,
        None => {
            let client = repository_search::client().await.map_err(|_| "无法创建网络连接")?;
            installed(&client, API, &tracked, &ai::data_dir()?).await?
        }
    };
    let comparison = Comparison { revision, repo: tracked.repo, changes: compare(base, local, app_install) };
    let rows = comparison.rows();
    let mut viewer = session.comparison.lock().map_err(|e| e.to_string())?;
    if viewer.requested != comparison.revision {
        return Err(CHANGED.into());
    }
    viewer.current = Some(Arc::new(comparison));
    Ok(rows)
}

fn text(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_PREVIEW {
        return Err("文件超过 512 KiB，无法预览".into());
    }
    std::str::from_utf8(bytes).ok().filter(|s| !s.contains('\0'))
        .map(str::to_owned).ok_or_else(|| "二进制或非 UTF-8 文件，无法逐行预览".into())
}

#[tauri::command]
pub async fn preview_local_change(
    revision: String, path: String, session: tauri::State<'_, Session>,
) -> Result<Preview, String> {
    let comparison = session.comparison.lock().map_err(|e| e.to_string())?.current.clone()
        .filter(|c| c.revision == revision).ok_or(CHANGED)?;
    preview(&comparison, &path).await
}

async fn preview(comparison: &Comparison, path: &str) -> Result<Preview, String> {
    let change = comparison.changes.get(path).ok_or(CHANGED)?;
    let mut notice = String::new();
    if let (Some(old), Some(new)) = (&change.before, &change.after) {
        if old.mode != new.mode {
            notice = if new.mode == "100755" { "已添加执行权限" } else { "已移除执行权限" }.into();
            if old.sha == new.sha {
                return Ok(Preview { before: String::new(), after: String::new(), notice });
            }
        }
    }
    let after = text(change.after.as_ref().and_then(|f| f.bytes.as_deref()).unwrap_or_default())?;
    let before = match &change.before {
        None => String::new(),
        Some(file) => match &file.bytes {
            Some(bytes) => text(bytes)?,
            None => {
                let client = repository_search::client().await.map_err(|_| "无法创建网络连接")?;
                let bytes = fetch(&client, API, &comparison.repo, "blobs", &file.sha, &ai::data_dir()?).await?;
                if blob_id(&bytes) != file.sha {
                    return Err("安装版本原文校验失败，请重试".into());
                }
                text(&bytes)?
            }
        }
    };
    if before.is_empty() && after.is_empty() {
        notice = if path.ends_with('/') { "空目录" } else { "空文件" }.into();
    }
    Ok(Preview { before, after, notice })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository_search::updates::tests::spawn_mock_github;
    use serde_json::json;
    use std::fs;

    #[test]
    fn offline_preview_shows_real_edits_only_and_rejects_stale_revisions() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let cache = home.join(".cache/org/demo/skills/demo");
        let local = home.join(".agents/skills/demo");
        for root in [&cache, &local] {
            fs::create_dir_all(root.join("refs")).unwrap();
        }
        fs::write(cache.join("SKILL.md"), "../../docs\nold\n").unwrap();
        fs::write(cache.join("refs/link.md"), "../../../docs").unwrap();
        fs::write(cache.join("refs/remove.md"), "deleted").unwrap();
        fs::write(local.join("SKILL.md"), "../../../.cache/org/demo/docs\nnew\n").unwrap();
        fs::write(local.join("refs/link.md"), "../../../../.cache/org/demo/docs").unwrap();
        fs::write(local.join("refs/.DS_Store"), "ignore").unwrap();
        fs::write(local.join("notes.md"), "added").unwrap();
        ai::write_json(&home.join(".agents"), super::super::LOCK, &json!({
            "skills": {"demo": {
                "sourceUrl": "https://github.com/org/demo", "skillPath": "skills/demo/SKILL.md",
                "skillFolderHash": super::super::tree_id(&cache).unwrap()
            }}
        })).unwrap();
        let revision = Current::load(home, "demo").unwrap().revision();
        let (tracked, app, files, base) = snapshot(home, "demo", &revision).unwrap();
        let comparison = Comparison {
            revision: revision.clone(), repo: tracked.repo.clone(), changes: compare(base.unwrap(), files, app),
        };
        let rows = comparison.rows();
        assert_eq!(rows.iter().map(|r| (r.path.as_str(), r.kind)).collect::<Vec<_>>(), [
            ("SKILL.md", "modified"), ("notes.md", "added"), ("refs/remove.md", "deleted"),
        ]);
        let read = |path| tauri::async_runtime::block_on(preview(&comparison, path));
        let doc = read("SKILL.md").unwrap();
        assert_eq!(doc.before, "../../docs\nold\n");
        assert_eq!(doc.after, "../../docs\nnew\n");
        assert_eq!(read("notes.md").unwrap().after, "added");
        assert_eq!(read("refs/remove.md").unwrap().before, "deleted");
        assert!(read("../outside").is_err());
        fs::write(cache.join("SKILL.md"), "another version").unwrap();
        assert!(cached(home, &tracked).is_none());
        fs::write(local.join("notes.md"), "changed again").unwrap();
        assert!(snapshot(home, "demo", &revision).is_err());
    }

    #[test]
    fn preview_uses_the_locked_tree_and_blob_instead_of_head() {
        let temp = tempfile::tempdir().unwrap();
        let tracked = Tracked { repo: "org/demo".into(), folder: "skills/demo".into(), hash: "a".repeat(40) };
        let id = blob_id(b"original");
        let (api, server) = spawn_mock_github(vec![
            (format!("/repos/org/demo/git/trees/{}?recursive=1", tracked.hash), "application/json",
                json!({"sha":tracked.hash, "tree":[
                    {"type":"blob","path":"SKILL.md","sha":id,"mode":"100644"}
                ]}).to_string()),
            (format!("/repos/org/demo/git/blobs/{id}"), "text/plain", "original".into()),
        ]);
        let client = Client::builder().no_proxy().build().unwrap();
        tauri::async_runtime::block_on(async {
            let files = installed(&client, &api, &tracked, temp.path()).await.unwrap();
            let file = &files["SKILL.md"];
            let bytes = fetch(&client, &api, &tracked.repo, "blobs", &file.sha, temp.path()).await.unwrap();
            assert_eq!(blob_id(&bytes), id);
            assert_eq!(text(&bytes).unwrap(), "original");
        });
        server.join().unwrap();
    }

    #[test]
    fn preview_rejects_binary_non_utf8_and_oversized_files() {
        assert!(text(b"a\0b").is_err());
        assert!(text(&[0xff]).is_err());
        assert!(text(&vec![b'x'; MAX_PREVIEW + 1]).is_err());
        assert_eq!(text(b"").unwrap(), "");
    }
}
