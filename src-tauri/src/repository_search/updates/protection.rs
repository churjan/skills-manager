pub mod changes;

use super::{format_utc_timestamp, validate_skill_name, ContentHash, APPLY_GATE, MAX_LOCAL_WALK_DEPTH, MAX_TOTAL_BYTES};
use crate::{ai, repository};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const LOCK: &str = ".skill-lock.json";
const RECORD: &str = "record.json";
const BACKUP_LIMIT: usize = 3;
const CHANGED: &str = "文件或安装记录已变化，已停止操作，请重新检查";

// Match Git's tree encoding locally, including binary blobs, executable bits and
// the trailing slash used when ordering a directory relative to sibling files.
pub(super) fn object(kind: &str, bytes: &[u8]) -> [u8; 20] {
    let mut digest = Sha1::new();
    digest.update(format!("{kind} {}\0", bytes.len()));
    digest.update(bytes);
    digest.finalize().into()
}

// Some installers redirect repository-relative links to ~/.cache/<owner>/<repo>.
// Only undo the exact route from ~/.agents/skills/<name> for comparison. The
// resulting *whole tree* must still match the recorded installation.
fn original_paths(bytes: &[u8], tracked: &repository::Tracked, depth: usize) -> Option<String> {
    let folder_depth = tracked.folder.split('/').count();
    if tracked.folder.is_empty() || folder_depth > MAX_LOCAL_WALK_DEPTH || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let cached = format!("{}.cache/{}", "../".repeat(depth + 3), tracked.repo);
    let original = "../".repeat(depth + folder_depth);
    let mut result = String::new();
    let mut last = 0;
    for (start, _) in text.match_indices(&cached) {
        let before = &text[..start];
        let end = start + cached.len();
        let after = &text[end..];
        let delimiter = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`');
        if !(before.is_empty() || before.ends_with(delimiter) || before.ends_with(['(', '=', '<'])
            || before.ends_with("$SCRIPT_DIR/") || before.ends_with("${SCRIPT_DIR}/"))
            || !(after.is_empty() || after.starts_with(delimiter) || after.starts_with(['/', ')', '>'])) {
            continue;
        }
        result.push_str(&text[last..start]);
        result.push_str(original.trim_end_matches('/'));
        last = end;
    }
    if last == 0 {
        return None;
    }
    result.push_str(&text[last..]);
    Some(result)
}

// Derive all comparisons from the same read. Keep raw bytes for transaction
// checks, approval tokens and backup integrity, even for ignored files.
#[derive(Debug, PartialEq)]
struct Trees<T> {
    raw: T,
    content: T,
    upstream: T,
}

impl Trees<String> {
    fn matches(&self, baseline: &str) -> bool {
        self.raw == baseline || self.content == baseline || self.upstream == baseline
    }
}

pub(crate) fn tree_id(path: &Path) -> Result<String, String> {
    Ok(tree_ids(path, None)?.raw)
}

fn tree_ids(path: &Path, tracked: Option<&repository::Tracked>) -> Result<Trees<String>, String> {
    scan_tree(path, tracked, &mut |_, _, _, _| {})
}

type Visit<'a> = dyn FnMut(&Path, &str, Vec<u8>, Option<String>) + 'a;

fn system_file(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

fn scan_tree(path: &Path, tracked: Option<&repository::Tracked>, visit: &mut Visit<'_>) -> Result<Trees<String>, String> {
    fn walk(path: &Path, depth: usize, remaining: &mut usize, count: &mut usize,
        tracked: Option<&repository::Tracked>, visit: &mut Visit<'_>) -> io::Result<Trees<[u8; 20]>> {
        if depth > MAX_LOCAL_WALK_DEPTH || !fs::symlink_metadata(path)?.is_dir() {
            return Err(io::Error::other("目录过深或不是实际目录"));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(path)? {
            *count += 1;
            if *count > 1024 {
                return Err(io::Error::other("目录条目过多"));
            }
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| io::Error::other("文件名无法识别"))?;
            let child = entry.path();
            let meta = fs::symlink_metadata(&child)?;
            let metadata = meta.is_file() && system_file(&name);
            let (mode, id) = if meta.is_dir() {
                ("40000", walk(&child, depth + 1, remaining, count, tracked, visit)?)
            } else if meta.is_file() {
                let mut bytes = Vec::new();
                fs::File::open(&child)?.take(*remaining as u64 + 1).read_to_end(&mut bytes)?;
                *remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| io::Error::other("目录超过 16 MiB"))?;
                #[cfg(unix)]
                let executable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o100 != 0;
                #[cfg(not(unix))]
                let executable = false;
                let raw = object("blob", &bytes);
                let normalized = tracked.and_then(|t| original_paths(&bytes, t, depth));
                let upstream = normalized.as_ref().map_or(raw, |text| object("blob", text.as_bytes()));
                let mode = if executable { "100755" } else { "100644" };
                if !metadata {
                    visit(&child, mode, bytes, normalized);
                }
                (mode, Trees { raw, content: raw, upstream })
            } else {
                return Err(io::Error::other(format!("包含软链接或特殊文件 {name}")));
            };
            let key = if meta.is_dir() { format!("{name}/") } else { name.clone() };
            entries.push((key, format!("{mode} {name}\0"), id, metadata));
        }
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut raw = Vec::new();
        let mut content = Vec::new();
        let mut upstream = Vec::new();
        for (_, header, id, metadata) in entries {
            raw.extend(header.as_bytes());
            raw.extend(id.raw);
            if !metadata {
                content.extend(header.as_bytes());
                content.extend(id.content);
                upstream.extend(header.as_bytes());
                upstream.extend(id.upstream);
            }
        }
        if depth > 0 && content.is_empty() {
            visit(path, "40000", vec![], None);
        }
        Ok(Trees {
            raw: object("tree", &raw),
            content: object("tree", &content),
            upstream: object("tree", &upstream),
        })
    }

    let mut remaining = MAX_TOTAL_BYTES;
    let mut count = 0;
    let mut portable = tracked.filter(|t| t.hash.len() == 64).map(|_| ContentHash::default());
    let id = walk(path, 0, &mut remaining, &mut count, tracked, &mut |child, mode, bytes, normalized| {
        let relative = child.strip_prefix(path).expect("child of scan root");
        if let Some(hash) = portable.as_mut() {
            let key = relative.to_string_lossy().replace('\\', "/");
            // An external lock cannot prove that excluded files or empty
            // directories are disposable. Require explicit approval for them.
            if mode == "40000" || ContentHash::excluded(&key) {
                portable = None;
            } else {
                hash.add(&key, bytes.clone());
            }
        }
        visit(relative, mode, bytes, normalized);
    })
        .map_err(|e| format!("无法完整检查技能目录，请手动处理：{e}"))?;
    let hex = |hash: [u8; 20]| hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let upstream = portable.map(ContentHash::finish).unwrap_or_else(|| hex(id.upstream));
    Ok(Trees { raw: hex(id.raw), content: hex(id.content), upstream })
}

fn real_directory(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(format!("不是实际目录：{}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("无法检查目录：{e}")),
    }
}

pub(crate) fn ensure_directory(path: &Path) -> Result<(), String> {
    if !real_directory(path)? {
        fs::create_dir(path).map_err(|e| format!("无法创建目录：{e}"))?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Backup {
    #[serde(default)]
    installed_at: Option<u64>,
    #[serde(default)]
    after_commit: Option<String>,
    previous: Value,
    before_tree: String,
    after_tree: String,
    previous_revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Protection {
    modified: bool,
    revision: String,
    backup_at: Option<String>,
    can_rollback: bool,
}

pub(super) struct Approval {
    pub revision: String,
    pub confirm_modified: bool,
}

pub(super) struct Current {
    name: String,
    pub(super) path: PathBuf,
    pub(super) tracked: repository::Tracked,
    entry: Value,
    tree: Trees<String>,
}

fn updated_entry(previous: &Value, hash: &str, timestamp: &str, commit: Option<&str>) -> Value {
    let mut entry = previous.clone();
    if previous.get("computedHash").is_some() && hash.len() == 64 {
        entry["computedHash"] = hash.into();
    }
    if previous.get("skillFolderHash").is_some() || previous.get("computedHash").is_none() {
        entry["skillFolderHash"] = hash.into();
    }
    entry["updatedAt"] = timestamp.into();
    if let Some(commit) = commit {
        entry["commit"] = commit.into();
        if let Some(fields) = entry.as_object_mut() {
            fields.remove("skillsManagerLocalTree");
        }
    }
    entry
}

fn backup_path(home: &Path, name: &str, entry: &Value) -> PathBuf {
    home.join(".agents/.skills-manager-backups")
        .join(ai::digest(&format!("{name}\0{entry}")))
}

fn created_at(path: &Path) -> Option<u64> {
    let created = fs::symlink_metadata(path).ok()?.created().ok()?;
    Some(created.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
}

// A matching backup identifies an in-app update. Avoid reading its contents
// when the lock already supplies an installation time.
pub(crate) fn installation_history(home: &Path, name: &str, entry: &Value) -> (Option<u64>, bool) {
    let slot = backup_path(home, name, entry);
    let record = slot.join(RECORD);
    let has_backup = fs::symlink_metadata(&record).is_ok_and(|meta| meta.is_file());
    let installed_at = repository::install_time(entry).or_else(|| {
        if !has_backup {
            return None;
        }
        // Legacy records lack a timestamp, but the original folder was moved intact.
        let backup: Backup = serde_json::from_slice(&fs::read(record).ok()?).ok()?;
        backup.installed_at.or_else(|| created_at(&slot.join("files")))
    });
    (installed_at, has_backup)
}

impl Current {
    pub(super) fn load(home: &Path, name: &str) -> Result<Self, String> {
        Self::load_with(home, name, &mut |_, _, _, _| {})
    }

    fn load_with(home: &Path, name: &str, visit: &mut Visit<'_>) -> Result<Self, String> {
        validate_skill_name(name)?;
        let agents = home.join(".agents");
        let managed = dunce::canonicalize(agents.join("skills")).map_err(|_| "找不到 .agents/skills 目录")?;
        let path = managed.join(name);
        if !real_directory(&path)? || dunce::canonicalize(&path).ok().as_ref() != Some(&path)
            || !path.join("SKILL.md").is_file() {
            return Err("仅支持 .agents/skills 下的实际技能目录".into());
        }
        let mut lock: Value = ai::read_json(&agents, LOCK)?;
        let entry = lock.get_mut("skills").and_then(|skills| skills.get_mut(name))
            .map(Value::take).ok_or("找不到技能安装记录")?;
        let tracked = repository::installed_entry(&entry).and_then(|e| e.tracked)
            .ok_or("找不到这个技能的上游记录")?;
        let tree = scan_tree(&path, Some(&tracked), visit)?;
        Ok(Self { name: name.into(), path, tracked, entry, tree })
    }

    fn revision_for(&self, entry: &Value, tree: &str) -> String {
        ai::digest(&format!("{}\0{}\0{entry}\0{tree}", self.name, self.path.display()))
    }

    pub(super) fn revision(&self) -> String {
        self.revision_for(&self.entry, &self.tree.raw)
    }

    fn backup(&self, home: &Path) -> Result<Option<Backup>, String> {
        self.backup_for(home, &self.entry)
    }

    fn backup_for(&self, home: &Path, entry: &Value) -> Result<Option<Backup>, String> {
        let slot = backup_path(home, &self.name, entry);
        if !real_directory(slot.parent().unwrap())? || !real_directory(&slot)? {
            return Ok(None);
        }
        let invalid = "备份不完整或内容已改变，请检查备份目录";
        let record = slot.join(RECORD);
        if !fs::symlink_metadata(&record).is_ok_and(|m| m.is_file()) {
            return Err(invalid.into());
        }
        let backup: Backup = serde_json::from_slice(&fs::read(record).map_err(|_| invalid)?)
            .map_err(|_| invalid)?;
        let timestamp = entry["updatedAt"].as_str().ok_or(invalid)?;
        let hash = entry["skillFolderHash"].as_str().filter(|s| !s.is_empty())
            .or_else(|| entry["computedHash"].as_str()).ok_or(invalid)?;
        if self.revision_for(&backup.previous, &backup.before_tree) != backup.previous_revision
            || repository::installed_entry(&backup.previous).and_then(|e| e.tracked).is_none()
            || updated_entry(&backup.previous, hash, timestamp, backup.after_commit.as_deref()) != *entry
            || tree_id(&slot.join("files"))? != backup.before_tree {
            return Err(invalid.into());
        }
        Ok(Some(backup))
    }

    // Called only after committing a new backup. Follow this installation's
    // verified chain, never enumerate unrelated backups or recovery folders.
    fn prune_history(&self, home: &Path, newest: &Path) {
        let mut entry = self.entry.clone();
        let mut seen = std::collections::HashSet::from([newest.to_owned()]);
        let mut expired = Vec::new();
        while let Ok(Some(backup)) = self.backup_for(home, &entry) {
            let slot = backup_path(home, &self.name, &entry);
            if !seen.insert(slot.clone()) {
                return;
            }
            if seen.len() > BACKUP_LIMIT {
                expired.push(slot);
            }
            entry = backup.previous;
        }
        for slot in expired.into_iter().rev() {
            if fs::remove_dir_all(slot.join("files")).is_err()
                || fs::remove_file(slot.join(RECORD)).is_err() {
                break;
            }
            let _ = fs::remove_dir(slot);
        }
    }

    fn local_baseline(&self) -> Option<&str> {
        let saved = &self.entry["skillsManagerLocalTree"];
        if saved["upstream"].as_str()? != self.tracked.hash {
            return None;
        }
        saved["local"].as_str()
    }

    fn inspect(&self, home: &Path) -> Result<Protection, String> {
        let backup = self.backup(home)?;
        // After an app update use the actual installed bytes as the baseline,
        // including on platforms that do not retain Git executable bits.
        let baseline = backup.as_ref().map(|b| b.after_tree.as_str())
            .or_else(|| self.local_baseline()).unwrap_or(&self.tracked.hash);
        let modified = !self.tree.matches(baseline);
        Ok(Protection {
            modified,
            revision: self.revision(),
            backup_at: backup.as_ref().and_then(|_| self.entry["updatedAt"].as_str().map(str::to_owned)),
            can_rollback: backup.is_some() && !modified,
        })
    }

    pub(super) fn check_update(&self, home: &Path, approval: &Approval) -> Result<(), String> {
        if approval.revision != self.revision() {
            return Err(CHANGED.into());
        }
        if self.inspect(home)?.modified && !approval.confirm_modified {
            return Err("检测到本地差异，请先确认备份并更新".into());
        }
        Ok(())
    }

    pub(super) fn install(&self, home: &Path, data: &Path, staging: &Path, hash: &str, commit: &str) -> Result<(), String> {
        let next = updated_entry(&self.entry, hash, &format_utc_timestamp(), Some(commit));
        let slot = backup_path(home, &self.name, &next);
        let record = Backup {
            after_commit: Some(commit.to_owned()),
            installed_at: installation_history(home, &self.name, &self.entry).0
                .or_else(|| created_at(&self.path)),
            previous: self.entry.clone(),
            previous_revision: self.revision(),
            before_tree: self.tree.raw.clone(),
            after_tree: tree_id(staging)?,
        };
        ensure_directory(slot.parent().unwrap())?;
        fs::create_dir(&slot).map_err(|e| format!("无法创建备份：{e}"))?;
        let files = slot.join("files");
        let result = ai::write_json(&slot, RECORD, &record).and_then(|_| {
            self.replace(home, data, staging, &files, &record.after_tree, next)
        });
        if result.is_ok() {
            self.prune_history(home, &slot);
        } else if matches!(fs::symlink_metadata(&files), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            let _ = fs::remove_file(slot.join(RECORD));
            let _ = fs::remove_dir(slot);
        }
        result
    }

    pub(super) fn rollback(&self, home: &Path, data: &Path, revision: &str) -> Result<(), String> {
        if self.revision() != revision {
            return Err(CHANGED.into());
        }
        let backup = self.backup(home)?.ok_or("没有与当前安装记录匹配的备份")?;
        if !self.tree.matches(&backup.after_tree) {
            return Err("更新后有本地修改，请先另存并恢复修改后再回滚".into());
        }
        let slot = backup_path(home, &self.name, &self.entry);
        let newer = slot.join("replaced");
        self.replace(home, data, &slot.join("files"), &newer, &backup.before_tree, backup.previous)?;
        // Never recursively delete a slot, which could hold recovery files.
        if tree_id(&newer).as_ref() == Ok(&self.tree.raw) {
            let _ = fs::remove_dir_all(newer);
        }
        let _ = fs::remove_file(slot.join(RECORD));
        let _ = fs::remove_dir(slot);
        Ok(())
    }

    // The same two-directory transaction handles forward and reverse moves.
    // Keep the lock only for the local commit, never across network requests.
    fn replace(&self, home: &Path, data: &Path, incoming: &Path, outgoing: &Path,
        expected: &str, next: Value) -> Result<(), String> {
        let _lock = ai::lock_file(data, "skill-lock.lock")?;
        let agents = home.join(".agents");
        let mut lock: Value = ai::read_json(&agents, LOCK)?;
        let managed = dunce::canonicalize(agents.join("skills")).map_err(|_| CHANGED)?;
        if managed.join(&self.name) != self.path || lock["skills"][&self.name] != self.entry
            || tree_id(&self.path)? != self.tree.raw
            || !matches!(fs::symlink_metadata(outgoing), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            return Err(CHANGED.into());
        }
        fs::rename(&self.path, outgoing).map_err(|e| format!("无法保留原目录，操作已取消：{e}"))?;
        let restore = |error: String| {
            match fs::rename(outgoing, &self.path) {
                Ok(()) => error,
                Err(e) => format!("{error}。恢复失败（{e}），原文件保留在 {}", outgoing.display()),
            }
        };
        if let Err(e) = fs::rename(incoming, &self.path) {
            return Err(restore(format!("无法替换目录：{e}")));
        }
        let commit = || -> Result<(), String> {
            if tree_id(&self.path)? != expected || tree_id(outgoing)? != self.tree.raw {
                return Err(CHANGED.into());
            }
            let fresh: Value = ai::read_json(&agents, LOCK)?;
            if fresh != lock {
                return Err(CHANGED.into());
            }
            lock["skills"][&self.name] = next;
            ai::write_json(&agents, LOCK, &lock)
        };
        if let Err(error) = commit() {
            if fs::rename(&self.path, incoming).is_err() {
                return Err(format!("{error}。恢复失败，原文件保留在 {}", outgoing.display()));
            }
            return Err(restore(error));
        }
        Ok(())
    }
}

#[tauri::command]
pub async fn inspect_skill_protection(name: String) -> Result<Protection, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let home = dirs::home_dir().ok_or("无法定位用户目录")?;
        Current::load(&home, &name)?.inspect(&home)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rollback_skill(name: String, revision: String) -> Result<(), String> {
    let _apply = APPLY_GATE.lock().await;
    tauri::async_runtime::spawn_blocking(move || {
        let home = dirs::home_dir().ok_or("无法定位用户目录")?;
        Current::load(&home, &name)?.rollback(&home, &ai::data_dir()?, &revision)
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let path = home.join(".agents/skills/demo");
        fs::create_dir_all(path.join("refs")).unwrap();
        fs::write(path.join("SKILL.md"), b"Old\n").unwrap();
        fs::write(path.join("refs/blob.bin"), b"A\0B").unwrap();
        fs::write(path.join("refs.md"), "note").unwrap();
        ai::write_json(&home.join(".agents"), LOCK, &json!({
            "version": 3, "skills": {
                "demo": {
                    "sourceUrl":"https://github.com/org/demo",
                    "skillPath":"SKILL.md",
                    // git write-tree for the three files above.
                    "skillFolderHash":"37622a258262cd7814c4cc37a0ffe9bd77651606",
                    "updatedAt":"2025-01-01T00:00:00Z", "extra":true
                },
                "other":{"skillFolderHash":"keep"}
            }
        })).unwrap();
        temp
    }

    fn stage(home: &Path, text: &str) -> PathBuf {
        let path = home.join("stage");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("SKILL.md"), text).unwrap();
        path
    }

    fn current(home: &Path) -> Current {
        Current::load(home, "demo").unwrap()
    }

    fn install(home: &Path, text: &str) {
        let incoming = stage(home, text);
        current(home).install(home, home, &incoming, &tree_id(&incoming).unwrap(), "commit").unwrap();
    }

    fn lock(home: &Path) -> Value {
        ai::read_json(&home.join(".agents"), LOCK).unwrap()
    }

    fn scanned(home: &Path) -> crate::inventory::Skill {
        crate::inventory::scan(home).skills.into_iter()
            .find(|skill| skill.directory == home.join(".agents/skills/demo")).unwrap()
    }

    #[test]
    fn installation_time_survives_updates_and_rollbacks_with_or_without_lock_time() {
        for timestamp in [Some(json!("2025-01-01T08:00:00.123+08:00")), None, Some(json!("invalid"))] {
            let temp = fixture();
            let home = temp.path();
            let mut initial = lock(home);
            if let Some(value) = timestamp {
                initial["skills"]["demo"]["installedAt"] = value;
            }
            ai::write_json(&home.join(".agents"), LOCK, &initial).unwrap();
            let original = scanned(home);
            assert!(!original.has_update_backup);
            let expected = if initial["skills"]["demo"]["installedAt"].as_str().is_some_and(|s| s.starts_with("2025")) {
                Some(1_735_689_600_123)
            } else {
                created_at(&original.directory)
            };
            assert_eq!(original.installed_at, expected);
            // Make the replacement's creation timestamp distinct on fast filesystems.
            std::thread::sleep(std::time::Duration::from_millis(10));
            for text in ["second", "third"] {
                install(home, text);
                let skill = scanned(home);
                assert_eq!(skill.installed_at, expected);
                assert!(skill.has_update_backup);
            }
            for has_backup in [true, false] {
                let version = current(home);
                version.rollback(home, home, &version.revision()).unwrap();
                let skill = scanned(home);
                assert_eq!(skill.installed_at, expected);
                assert_eq!(skill.has_update_backup, has_backup);
            }
            assert_eq!(lock(home), initial);
        }
    }

    #[test]
    fn new_agent_link_keeps_its_own_installation_time() {
        let temp = fixture();
        let home = temp.path();
        install(home, "second");
        let link = home.join(".cursor").join("skills").join("demo");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        crate::link_test_directory(&link, &home.join(".agents").join("skills").join("demo"));
        let alias = crate::inventory::scan(home).skills.into_iter()
            .find(|skill| skill.directory == link).unwrap();
        assert!(alias.linked);
        assert!(!alias.has_update_backup);
        assert_eq!(alias.installed_at, created_at(&link));
    }

    #[test]
    fn only_exact_cache_adaptations_are_ignored_alongside_system_files() {
        let temp = fixture();
        let home = temp.path();
        let path = current(home).path;
        let doc = path.join("SKILL.md");
        let script = path.join("refs/run.sh");
        fs::write(&doc, "[gallery](../../docs/index.html)").unwrap();
        fs::write(&script, r#"cd "$SCRIPT_DIR/../../..""#).unwrap();
        let mut initial = lock(home);
        initial["skills"]["demo"]["skillPath"] = "skills/demo/SKILL.md".into();
        initial["skills"]["demo"]["skillFolderHash"] = tree_id(&path).unwrap().into();
        ai::write_json(&home.join(".agents"), LOCK, &initial).unwrap();

        let adapted = "[gallery](../../../.cache/org/demo/docs/index.html)";
        fs::write(&doc, adapted).unwrap();
        fs::write(&script, r#"cd "$SCRIPT_DIR/../../../../.cache/org/demo""#).unwrap();
        for file in [".DS_Store", "refs/Thumbs.db", "refs/desktop.ini"] {
            fs::write(path.join(file), "metadata").unwrap();
        }
        let clean = current(home);
        assert!(!clean.inspect(home).unwrap().modified);
        clean.check_update(home, &Approval {
            revision: clean.revision(), confirm_modified: false,
        }).unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), adapted);

        for edited in [
            format!("{adapted} local note"),
            adapted.replace("org/demo", "org/other"),
            adapted.replace("index.html", "local.html"),
            adapted.replace("../../../", "../../../../"),
        ] {
            fs::write(&doc, edited).unwrap();
            let changed = current(home);
            assert!(changed.inspect(home).unwrap().modified);
            assert!(changed.check_update(home, &Approval {
                revision: changed.revision(), confirm_modified: false,
            }).is_err());
        }
        fs::write(&doc, adapted).unwrap();
        fs::write(path.join(".notes"), "keep").unwrap();
        assert!(current(home).inspect(home).unwrap().modified);
        fs::remove_file(path.join(".notes")).unwrap();
        fs::remove_file(script).unwrap();
        assert!(current(home).inspect(home).unwrap().modified);
    }

    #[test]
    fn cache_rewrites_require_text_and_an_exact_repository_path() {
        let tracked = repository::Tracked {
            repo: "org/demo".into(), folder: "skills/demo".into(), hash: String::new(),
        };
        for input in [
            "x\0../../../.cache/org/demo/docs",
            "../../../.cache/org/demo-fork/docs",
            "other/../../../.cache/org/demo/docs",
            "~/.cache/org/demo/docs",
            "../../.cache/org/demo/docs",
        ] {
            assert_eq!(original_paths(input.as_bytes(), &tracked, 0), None);
        }
        let links = "('../../../.cache/org/demo/a') `../../../.cache/org/demo`";
        assert_eq!(original_paths(links.as_bytes(), &tracked, 0).unwrap(), "('../../a') `../..`");
    }

    #[test]
    fn rollback_ignores_metadata_but_protects_local_edits_and_restores_original_bytes() {
        let temp = fixture();
        let home = temp.path();
        let path = current(home).path;
        fs::write(path.join(".DS_Store"), "original").unwrap();
        assert!(!current(home).inspect(home).unwrap().modified);
        install(home, "updated");
        fs::write(path.join(".DS_Store"), "new").unwrap();
        let updated = current(home);
        assert!(updated.inspect(home).unwrap().can_rollback);
        fs::write(path.join("SKILL.md"), "my edit").unwrap();
        let edited = current(home);
        assert!(edited.inspect(home).unwrap().modified);
        assert!(!edited.inspect(home).unwrap().can_rollback);
        assert!(edited.rollback(home, home, &edited.revision()).is_err());
        fs::write(path.join("SKILL.md"), "updated").unwrap();
        updated.rollback(home, home, &updated.revision()).unwrap();
        assert_eq!(fs::read(path.join(".DS_Store")).unwrap(), b"original");
        assert!(!current(home).inspect(home).unwrap().modified);
    }

    #[test]
    fn checks_git_tree_and_requires_fresh_consent_for_local_changes() {
        let temp = fixture();
        let home = temp.path();
        let original = current(home);
        let clean = original.inspect(home).unwrap();
        assert!(!clean.modified);
        assert!(clean.backup_at.is_none());
        let mut approval = Approval { revision: clean.revision, confirm_modified: false };
        original.check_update(home, &approval).unwrap();
        fs::write(original.path.join("refs/blob.bin"), b"A\0C").unwrap();
        let edited = current(home);
        assert!(edited.inspect(home).unwrap().modified);
        approval.revision = edited.revision();
        assert!(edited.check_update(home, &approval).is_err());
        approval.confirm_modified = true;
        edited.check_update(home, &approval).unwrap();
        fs::remove_file(original.path.join("refs.md")).unwrap();
        assert!(current(home).check_update(home, &approval).is_err());
        assert!(current(home).inspect(home).unwrap().modified);
    }

    #[test]
    fn keeps_three_verified_backups_without_touching_other_directories() {
        let temp = fixture();
        let home = temp.path();
        let root = home.join(".agents/.skills-manager-backups");
        let unrelated = root.join("unrelated/files");
        fs::create_dir_all(&unrelated).unwrap();
        fs::write(unrelated.join("SKILL.md"), "untouched").unwrap();
        for version in ["2", "3", "4", "5", "6"] {
            install(home, version);
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), 4);
        for expected in ["5", "4", "3"] {
            let now = current(home);
            now.rollback(home, home, &now.revision()).unwrap();
            assert_eq!(fs::read_to_string(now.path.join("SKILL.md")).unwrap(), expected);
        }
        assert!(!current(home).inspect(home).unwrap().can_rollback);
        assert_eq!(fs::read_to_string(unrelated.join("SKILL.md")).unwrap(), "untouched");
    }

    #[test]
    fn rollback_restores_only_the_selected_entry_and_follows_backup_history() {
        let temp = fixture();
        let home = temp.path();
        let original = lock(home);
        install(home, "second");
        let second = current(home);
        assert_eq!(second.entry["extra"], true);
        assert_eq!(lock(home)["version"], 3);
        assert_eq!(lock(home)["skills"]["other"], original["skills"]["other"]);
        install(home, "third");
        let mut other_change = lock(home);
        other_change["skills"]["other"]["new"] = true.into();
        ai::write_json(&home.join(".agents"), LOCK, &other_change).unwrap();
        let third = current(home);
        assert!(third.inspect(home).unwrap().can_rollback);
        third.rollback(home, home, &third.revision()).unwrap();
        assert_eq!(current(home).entry, second.entry);
        assert_eq!(fs::read_to_string(second.path.join("SKILL.md")).unwrap(), "second");
        let restored = current(home);
        restored.rollback(home, home, &restored.revision()).unwrap();
        assert_eq!(current(home).entry, original["skills"]["demo"]);
        assert_eq!(lock(home)["skills"]["other"]["new"], true);
        assert!(!current(home).inspect(home).unwrap().can_rollback);
        assert_eq!(fs::read(second.path.join("refs/blob.bin")).unwrap(), b"A\0B");
    }

    #[test]
    fn rejects_edits_during_download_and_changed_installation_records() {
        let temp = fixture();
        let home = temp.path();
        let original = current(home);
        let incoming = stage(home, "new");
        fs::write(original.path.join("notes.md"), "keep").unwrap();
        assert!(original.install(home, home, &incoming, "next", "commit").is_err());
        assert_eq!(fs::read_to_string(original.path.join("notes.md")).unwrap(), "keep");
        let revised = current(home);
        let mut changed = lock(home);
        changed["skills"]["demo"]["sourceUrl"] = "https://github.com/other/demo".into();
        ai::write_json(&home.join(".agents"), LOCK, &changed).unwrap();
        assert!(revised.install(home, home, &incoming, "next", "commit").is_err());
        assert_eq!(lock(home), changed);
        assert!(incoming.is_dir());
    }

    #[test]
    fn rejects_modified_current_files_or_damaged_backup() {
        let temp = fixture();
        let home = temp.path();
        install(home, "updated");
        let v2 = current(home);
        let before = lock(home);
        let notes = v2.path.join("notes.md");
        fs::write(&notes, "keep").unwrap();
        let changed = current(home);
        assert!(!changed.inspect(home).unwrap().can_rollback);
        assert!(changed.rollback(home, home, &changed.revision()).is_err());
        assert_eq!(fs::read_to_string(&notes).unwrap(), "keep");
        fs::remove_file(notes).unwrap();
        let files = backup_path(home, &v2.name, &v2.entry).join("files");
        fs::write(files.join("SKILL.md"), "damaged").unwrap();
        assert!(v2.rollback(home, home, &v2.revision()).is_err());
        assert_eq!(current(home).tree, v2.tree);
        assert_eq!(lock(home), before);
    }

    #[test]
    fn refuses_changed_backup_metadata_and_mismatched_installations() {
        let temp = fixture();
        let home = temp.path();
        install(home, "new");
        let updated = current(home);
        let slot = backup_path(home, &updated.name, &updated.entry);
        let mut record: Value = ai::read_json(&slot, RECORD).unwrap();
        record["previous"]["skillFolderHash"] = "corrupted".into();
        ai::write_json(&slot, RECORD, &record).unwrap();
        assert!(updated.rollback(home, home, &updated.revision()).is_err());
        let mut changed = lock(home);
        changed["skills"]["demo"]["sourceUrl"] = "https://github.com/other/demo".into();
        ai::write_json(&home.join(".agents"), LOCK, &changed).unwrap();
        assert!(!current(home).inspect(home).unwrap().can_rollback);
        assert_eq!(current(home).tree, updated.tree);
        assert!(slot.join("files").is_dir());
    }

    #[test]
    fn failed_commit_restores_both_directories_and_keeps_lock() {
        let temp = fixture();
        let home = temp.path();
        let original = current(home);
        let before = lock(home);
        let incoming = stage(home, "new");
        let outgoing = home.join("old");
        assert!(original.replace(home, home, &incoming, &outgoing, "wrong tree", Value::Null).is_err());
        assert_eq!(lock(home), before);
        assert_eq!(current(home).tree, original.tree);
        assert_eq!(fs::read_to_string(incoming.join("SKILL.md")).unwrap(), "new");
        assert!(!outgoing.exists());
    }

    #[test]
    fn rejects_links_in_backup_location_or_skill() {
        let temp = fixture();
        let home = temp.path();
        let original = current(home);
        let external = home.join("external");
        fs::create_dir(&external).unwrap();
        crate::link_test_directory(&home.join(".agents").join(".skills-manager-backups"), &external);
        assert!(original.install(home, home, &stage(home, "new"), "new", "commit").is_err());
        assert_eq!(external.read_dir().unwrap().count(), 0);
        assert_eq!(current(home).tree, original.tree);
        crate::link_test_directory(&original.path.join("linked-dir"), &external);
        assert!(Current::load(home, "demo").is_err());
    }
}
