use crate::{inventory::path_key, repository, Session};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

#[derive(Clone)]
pub(crate) struct ScannedEntry {
    pub target: PathBuf,
    pub root: PathBuf,
    pub linked: bool,
    pub lock_name: Option<String>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReport {
    pub removed_links: usize,
    pub recycled_dirs: usize,
}

fn is_strict_child(path: &Path, root: &Path) -> bool {
    let p = path_key(path);
    let r = path_key(root);
    p != r && p.starts_with(&r)
}

pub(crate) fn remove_link_only(link: &Path, expected_target: &Path) -> Result<(), String> {
    let meta = match fs::symlink_metadata(link) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("无法读取链接信息：{error}")),
    };
    if !meta.file_type().is_symlink() {
        return Err("目标不是软链接，已中止操作以防误删实际目录".into());
    }
    if path_key(link) == path_key(expected_target) {
        return Err("目标路径与实际目录一致，已中止操作".into());
    }
    if let Ok(resolved) = dunce::canonicalize(link) {
        if path_key(&resolved) != path_key(expected_target) {
            return Err("软链接指向已发生变化，请刷新后重试".into());
        }
    }
    fs::remove_dir(link)
        .or_else(|error| {
            if !meta.is_dir() {
                fs::remove_file(link)
            } else {
                Err(error)
            }
        })
        .map_err(|error| format!("无法移除软链接：{error}"))
}

#[cfg(windows)]
fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        Win32::UI::Shell::{
            FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
            FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
            FOF_NOERRORUI, FOF_SILENT,
        },
    };

    let canonical = dunce::canonicalize(path)
        .map_err(|error| format!("无法定位待删除目录：{error}"))?;
    if !canonical.is_dir() {
        return Err("待删除目标不是目录".into());
    }
    let wide: Vec<u16> = canonical
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    std::thread::spawn(move || -> Result<(), String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                .ok()
                .map_err(|error| format!("无法初始化系统回收站组件：{error}"))?;

            let result = (|| -> Result<(), String> {
                let file_op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)
                    .map_err(|error| format!("无法创建回收站操作：{error}"))?;
                let flags = FOFX_RECYCLEONDELETE
                    | FOFX_ADDUNDORECORD
                    | FOF_ALLOWUNDO
                    | FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT;
                file_op
                    .SetOperationFlags(flags)
                    .map_err(|error| format!("无法配置回收站选项：{error}"))?;
                let item: IShellItem =
                    SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
                        .map_err(|error| format!("无法访问待删除目录：{error}"))?;
                file_op
                    .DeleteItem(&item, None)
                    .map_err(|error| format!("无法将目录加入回收站队列：{error}"))?;
                file_op
                    .PerformOperations()
                    .map_err(|error| format!("移入回收站失败（请检查目录是否被占用）：{error}"))?;
                if file_op
                    .GetAnyOperationsAborted()
                    .map_err(|error| format!("无法确认回收站操作结果：{error}"))?
                    .as_bool()
                {
                    return Err("移入回收站被取消或失败，请检查文件是否被占用".into());
                }
                Ok(())
            })();

            CoUninitialize();
            result
        }
    })
    .join()
    .map_err(|_| "回收站操作线程异常退出".to_owned())??;

    if canonical.exists() {
        return Err("目录仍存在，未能移入回收站，请检查是否被占用".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSURL};

    let url = NSURL::from_directory_path(path).ok_or("无法定位待删除目录")?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| format!("移入废纸篓失败：{error}"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn move_to_recycle_bin(_path: &Path) -> Result<(), String> {
    Err("当前平台不支持移入回收站".into())
}

fn walk_warnings(dir: &Path, depth: usize, has_git: &mut bool, has_env: &mut bool) {
    if depth > 2 || (*has_git && *has_env) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == ".git" {
            *has_git = true;
            continue;
        }
        if matches!(name.as_str(), ".venv" | "venv" | "node_modules" | ".env")
            || name.starts_with(".env.")
        {
            *has_env = true;
            if meta.is_dir() {
                continue;
            }
        }
        if meta.is_dir() && !meta.file_type().is_symlink() {
            walk_warnings(&path, depth + 1, has_git, has_env);
        }
    }
}

fn collect_delete_warnings(target: &Path) -> Vec<String> {
    let mut has_git = false;
    let mut has_env = false;
    walk_warnings(target, 0, &mut has_git, &mut has_env);
    let mut warnings = Vec::new();
    if has_git {
        warnings.push("包含 .git 仓库，请确认没有未提交的本地改动".to_owned());
    }
    if has_env {
        warnings.push("包含本地运行环境或配置文件（如 .venv / node_modules / .env）".to_owned());
    }
    warnings
}

#[tauri::command]
pub fn inspect_delete_warnings(targets: Vec<PathBuf>, app: AppHandle) -> Result<Vec<String>, String> {
    let session = app.state::<Session>();
    let entries = session.entries.lock().map_err(|e| e.to_string())?;
    let mut warnings = BTreeSet::new();
    for target in targets {
        let key = path_key(&target);
        if entries.values().any(|entry| path_key(&entry.target) == key) {
            for warning in collect_delete_warnings(&target) {
                warnings.insert(warning);
            }
        }
    }
    Ok(warnings.into_iter().collect())
}

#[tauri::command]
pub async fn remove_skill_link(directory: PathBuf, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Session>();
        let mut entries = session.entries.lock().map_err(|e| e.to_string())?;
        let dir_key = path_key(&directory);
        let matched_key = entries
            .keys()
            .find(|path| path_key(path) == dir_key)
            .cloned()
            .ok_or("目录已变更，请刷新")?;
        let entry = entries.get(&matched_key).cloned().unwrap();
        if !entry.linked || !is_strict_child(&matched_key, &entry.root) {
            return Err("仅支持移除软链接，实际目录请使用「删除技能」".into());
        }
        remove_link_only(&matched_key, &entry.target)?;
        entries.remove(&matched_key);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn delete_skill_targets(
    entries: &mut HashMap<PathBuf, ScannedEntry>,
    selected_targets: &[PathBuf],
    home: &Path,
    data_dir: &Path,
    recycle: impl Fn(&Path) -> Result<(), String>,
) -> Result<DeleteReport, String> {
    if selected_targets.is_empty() {
        return Err("请至少选择一个要删除的目录".into());
    }

    let mut report = DeleteReport::default();
    let mut seen_targets = BTreeSet::new();
    let managed = home.join(".agents/skills");

    for raw_target in selected_targets {
        let target_key = path_key(raw_target);
        if !seen_targets.insert(target_key.clone()) {
            continue;
        }

        let related: Vec<(PathBuf, ScannedEntry)> = entries
            .iter()
            .filter(|(_, entry)| path_key(&entry.target) == target_key)
            .map(|(path, entry)| (path.clone(), entry.clone()))
            .collect();
        if related.is_empty() {
            return Err("目录已变更，请重新扫描".into());
        }

        let canonical_target = dunce::canonicalize(raw_target)
            .map_err(|_| "待删除目录已不存在，请重新扫描".to_owned())?;
        if path_key(&canonical_target) != target_key || !canonical_target.is_dir() {
            return Err("待删除目标无效，请重新扫描".into());
        }

        let allowed_child = related
            .iter()
            .any(|(path, entry)| is_strict_child(path, &entry.root))
            && related
                .iter()
                .all(|(_, entry)| path_key(&canonical_target) != path_key(&entry.root));
        if !allowed_child {
            return Err("不允许删除扫描根目录".into());
        }

        // Record each link before recycling, while even relative and chained links resolve.
        let mut links = Vec::new();
        for (path, entry) in related.iter().filter(|(_, entry)| entry.linked) {
            let destination = match fs::read_link(path) {
                Ok(destination) => destination,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("无法确认软链接 {}：{error}", path.display())),
            };
            let resolved = dunce::canonicalize(path).map_err(|e| e.to_string())?;
            if path_key(&resolved) != path_key(&entry.target) {
                return Err("软链接指向已发生变化，请刷新后重试".into());
            }
            links.push((path, destination));
        }

        recycle(&canonical_target)?;
        report.recycled_dirs += 1;

        let lock_name = related
            .iter()
            .find_map(|(_, entry)| entry.lock_name.clone())
            .or_else(|| {
                (canonical_target.parent() == Some(managed.as_path()))
                    .then(|| canonical_target.file_name()?.to_str().map(str::to_owned))
                    .flatten()
            });
        if let Some(name) = lock_name {
            let _ = repository::remove_lock_entry_in(home, data_dir, &name);
        }

        let mut cleanup_errors = Vec::new();
        for (path, destination) in links {
            match fs::read_link(path) {
                Ok(current) if current == destination => {
                    match remove_link_only(path, &canonical_target) {
                        Ok(()) => report.removed_links += 1,
                        Err(error) => cleanup_errors.push(format!("{}：{error}", path.display())),
                    }
                }
                Ok(_) => cleanup_errors.push(format!("{} 已改变指向，已保留", path.display())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => cleanup_errors.push(format!("{}：{error}", path.display())),
            }
        }
        for (path, _) in related {
            entries.remove(&path);
        }
        if !cleanup_errors.is_empty() {
            return Err(format!("实际目录已移入回收站，部分链接未清理，请刷新并检查：{}", cleanup_errors.join("；")));
        }
    }

    Ok(report)
}

#[tauri::command]
pub async fn delete_skill(targets: Vec<PathBuf>, app: AppHandle) -> Result<DeleteReport, String> {
    let _apply = crate::repository_search::updates::APPLY_GATE.lock().await;
    tauri::async_runtime::spawn_blocking(move || {
        let home = dirs::home_dir().ok_or("无法定位用户目录")?;
        let data_dir = crate::ai::data_dir()?;
        let session = app.state::<Session>();
        let mut entries = session.entries.lock().map_err(|e| e.to_string())?;
        delete_skill_targets(
            &mut entries,
            &targets,
            &home,
            &data_dir,
            move_to_recycle_bin,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_git_and_environment_warnings() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("complex");
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".venv")).unwrap();
        let warnings = collect_delete_warnings(&dir);
        assert_eq!(warnings.len(), 2);

        let clean = temp.path().join("clean");
        fs::create_dir_all(&clean).unwrap();
        fs::write(clean.join("SKILL.md"), "# Clean").unwrap();
        assert!(collect_delete_warnings(&clean).is_empty());
    }

    #[test]
    fn removes_link_only_and_recycles_actual_dir_with_lock_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let data_dir = temp.path().join("data");
        let trash = temp.path().join("recycle");
        fs::create_dir_all(&trash).unwrap();

        let actual = home.join(".agents").join("skills").join("demo");
        let cursor_root = home.join(".cursor").join("skills");
        let link = cursor_root.join("demo");
        fs::create_dir_all(&actual).unwrap();
        fs::create_dir_all(&cursor_root).unwrap();
        fs::write(actual.join("SKILL.md"), "# Demo").unwrap();
        fs::write(
            home.join(".agents/.skill-lock.json"),
            serde_json::json!({
                "skills": {
                    "demo": {"source": "org/demo"},
                    "keep": {"source": "org/keep"}
                }
            })
            .to_string(),
        )
        .unwrap();

        crate::link_test_directory(&link, &actual);

        // Refuses to remove a real directory via remove_link_only.
        assert!(remove_link_only(&actual, &actual).is_err());
        assert!(actual.join("SKILL.md").exists());

        // Removing the junction keeps the actual folder intact.
        let canonical_actual = dunce::canonicalize(&actual).unwrap();
        remove_link_only(&link, &canonical_actual).unwrap();
        assert!(!link.exists());
        assert!(actual.join("SKILL.md").exists());

        // Re-create junction and test full delete_skill_targets.
        crate::link_test_directory(&link, &actual);

        let mut entries = HashMap::from([
            (
                actual.clone(),
                ScannedEntry {
                    target: canonical_actual.clone(),
                    root: home.join(".agents/skills"),
                    linked: false,
                    lock_name: Some("demo".into()),
                },
            ),
            (
                link.clone(),
                ScannedEntry {
                    target: canonical_actual.clone(),
                    root: cursor_root.clone(),
                    linked: true,
                    lock_name: Some("demo".into()),
                },
            ),
        ]);
        let failure = delete_skill_targets(
            &mut entries,
            std::slice::from_ref(&canonical_actual),
            &home,
            &data_dir,
            |_| Err("模拟回收失败".into()),
        );
        assert_eq!(failure.unwrap_err(), "模拟回收失败");
        assert_eq!(fs::read_to_string(link.join("SKILL.md")).unwrap(), "# Demo");
        assert_eq!(dunce::canonicalize(&link).unwrap(), canonical_actual);
        assert_eq!(entries.len(), 2);

        let report = delete_skill_targets(
            &mut entries,
            std::slice::from_ref(&canonical_actual),
            &home,
            &data_dir,
            |path| {
                fs::rename(path, trash.join("demo")).map_err(|e| e.to_string())
            },
        )
        .unwrap();

        assert_eq!(
            report,
            DeleteReport {
                removed_links: 1,
                recycled_dirs: 1,
            }
        );
        assert!(!link.exists());
        assert!(!actual.exists());
        assert!(trash.join("demo/SKILL.md").is_file());
        assert!(entries.is_empty());

        let lock: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(home.join(".agents/.skill-lock.json")).unwrap())
                .unwrap();
        assert!(lock["skills"].get("demo").is_none());
        assert_eq!(lock["skills"]["keep"]["source"], "org/keep");
    }
}
