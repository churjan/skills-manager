#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod delete;
mod install;
mod inventory;
mod network;
mod repository;
mod repository_search;

use inventory::Inventory;
use std::{collections::HashMap, path::PathBuf, process::Command, sync::Mutex};
use tauri::{AppHandle, Manager};

#[derive(Default)]
struct Session {
    agent_folders: Mutex<std::collections::BTreeMap<String, PathBuf>>,
    installs: Mutex<install::Catalog>,
    comparison: Mutex<repository_search::updates::protection::changes::Viewer>,
    entries: Mutex<HashMap<PathBuf, delete::ScannedEntry>>,
    repository_plan: Mutex<std::sync::Arc<repository_search::reconcile::Plan>>,
}

#[tauri::command]
async fn scan_skills(app: AppHandle) -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Session>();
        let home = dirs::home_dir().ok_or("无法定位用户目录")?;
        let extra = install::targets::additional_roots();
        let mut result = inventory::scan_with_roots(&home, extra.as_deref().unwrap_or_default());
        if let Err(message) = extra {
            result.errors.push(message);
        }
        session.installs.lock().map_err(|e| e.to_string())?.record_installed(&result.skills);
        if result.errors.is_empty() {
            if let Err(message) = ai::prune_skill_caches(&result.skills) {
                result.errors.push(format!("无法清理技能缓存：{message}"));
            }
        }
        // Capture only skills without an authoritative local source, before
        // inferred URLs are applied for instant, offline display.
        let plan = repository_search::reconcile::Plan::new(&result.skills);
        repository_search::apply_cached_repositories(&mut result.skills);
        *session.entries.lock().map_err(|e| e.to_string())? = result
            .skills
            .iter()
            .map(|skill| {
                (
                    skill.directory.clone(),
                    delete::ScannedEntry {
                        target: skill.target.clone(),
                        root: skill.root.clone(),
                        linked: skill.linked,
                        lock_name: skill.lock_name.clone(),
                    },
                )
            })
            .collect();
        *session.repository_plan.lock().map_err(|e| e.to_string())? = plan.into();
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_directory(directory: PathBuf, app: AppHandle) -> Result<(), String> {
    let session = app.state::<Session>();
    let expected = session
        .entries
        .lock()
        .map_err(|e| e.to_string())?
        .get(&directory)
        .map(|entry| entry.target.clone())
        .ok_or("目录已变更，请刷新")?;
    let target = dunce::canonicalize(directory).map_err(|e| e.to_string())?;
    if target != expected || !target.is_dir() {
        return Err("目录已变更，请刷新".into());
    }
    open_in_default_app(target)
}

#[tauri::command]
async fn open_github_repository(url: String) -> Result<(), String> {
    if repository::github_url(&url).as_deref() != Some(url.as_str()) {
        return Err("无效的 GitHub 仓库地址".into());
    }
    open_in_default_app(&url)
}

/// Open a file path or validated address in the default handler.
#[cfg(target_os = "macos")]
fn open_in_default_app(arg: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    let output = Command::new("/usr/bin/open")
        .arg(arg)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr.trim();
    if message.is_empty() {
        Err(format!("系统 open 命令失败（{}）", output.status))
    } else {
        Err(message.to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
fn open_in_default_app(arg: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    #[cfg(windows)]
    let opener =
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("找不到 Windows 目录")?).join("explorer.exe");
    #[cfg(not(windows))]
    let opener = "xdg-open";
    Command::new(opener)
        .arg(arg)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
#[cfg(target_os = "macos")]
#[test]
fn open_reports_missing_path() {
    let fixture = tempfile::tempdir().unwrap();
    let error = open_in_default_app(fixture.path().join("missing-skill")).unwrap_err();
    assert!(!error.is_empty());
}

#[cfg(test)]
fn link_test_directory(link: &std::path::Path, target: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    junction::create(target, link).unwrap();
}

fn main() {
    tauri::Builder::default()
        .manage(Session::default())
        .invoke_handler(tauri::generate_handler![
            scan_skills,
            install::targets::list_install_targets,
            install::targets::save_agents,
            install::targets::pick_agent_directory,
            install::pick_install_source,
            install::clear_install_skills,
            install::discover_install_skills,
            install::preview_install_skill,
            install::install_skills,
            open_directory,
            open_github_repository,
            repository_search::find_github_repository,
            repository_search::reconcile::reconcile_repositories,
            repository_search::load_repository_lookups,
            repository_search::updates::check_skill_updates,
            repository_search::updates::skill_upstream_time,
            repository_search::updates::update_skill,
            repository_search::updates::protection::inspect_skill_protection,
            repository_search::updates::protection::changes::list_local_changes,
            repository_search::updates::protection::changes::preview_local_change,
            repository_search::updates::protection::rollback_skill,
            repository_search::updates::open_skill_changes,
            delete::inspect_delete_warnings,
            delete::remove_skill_link,
            delete::delete_skill,
            ai::config::ai_settings,
            ai::config::read_ai_model,
            ai::config::save_ai_model,
            ai::config::remove_ai_model,
            ai::config::save_ai_preferences,
            ai::test_ai_settings,
            ai::load_summaries,
            ai::generate_summary
        ])
        .run(tauri::generate_context!())
        .expect("Skill 管理窗口启动失败");
}
