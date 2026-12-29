use super::{
    catalog::AGENTS,
    detect::detect,
    locations::{builtin, legacy_roots, SHARED},
};
use crate::{
    ai,
    inventory::{excluded, path_key},
    Session,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};
use tauri::{async_runtime::spawn_blocking, State, WebviewWindow};

const FILE: &str = "agents.json";

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Preferences {
    enabled: Option<HashSet<String>>,
    custom: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    folders: BTreeMap<String, PathBuf>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallTarget {
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_label: Option<String>,
    uses_shared: bool,
    label: String,
    path: String,
    shared: bool,
    enabled: bool,
    detected: bool,
    custom: bool,
    name: Option<String>,
}

fn custom_id(dir: &Path) -> String {
    format!("custom:{}", ai::digest(&path_key(dir).to_string_lossy()))
}
fn custom_name(dir: &Path) -> String {
    let base = if dir
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("skills"))
    {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    };
    base.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .trim_start_matches('.')
        .to_owned()
}
fn home_dir() -> Result<PathBuf, String> {
    dunce::canonicalize(dirs::home_dir().ok_or("无法定位用户目录")?).map_err(|e| e.to_string())
}
fn display(home: &Path, root: &Path) -> String {
    let path = match root.strip_prefix(home) {
        Ok(relative) => format!("~/{}", relative.display()),
        Err(_) => root.display().to_string(),
    };
    format!("{}/", path.replace('\\', "/"))
}

struct Registry {
    home: PathBuf,
    settings: Preferences,
    detected: HashSet<String>,
    previous_labels: BTreeMap<String, String>,
}
impl Registry {
    fn load(data: &Path, refresh: bool) -> Result<Self, String> {
        let home = home_dir()?;
        let settings: Preferences = ai::read_json(data, FILE)?;
        let detected = if refresh || settings.enabled.is_none() {
            detect(&home)
        } else {
            HashSet::new()
        };
        Ok(Self::new(home, settings, detected))
    }

    fn new(home: PathBuf, mut settings: Preferences, detected: HashSet<String>) -> Self {
        // A newly supported agent may already have a user-added destination.
        // Reuse its selection on an exact match, without moving any files or
        // writing preferences until the user actually saves the settings.
        let mut previous_labels = BTreeMap::new();
        // Previously selected project or vendor folders remain explicit custom paths.
        for (label, path) in std::mem::take(&mut settings.folders) {
            let id = custom_id(&path);
            if let Some(enabled) = &mut settings.enabled {
                if enabled.remove(&label) {
                    enabled.insert(id.clone());
                }
            }
            if !settings.custom.contains(&path) {
                settings.custom.push(path);
            }
            previous_labels.insert(id, label);
        }
        if !settings.custom.is_empty() {
            let shared = path_key(&home.join(".agents/skills"));
            let mut dedicated = BTreeMap::new();
            for &(label, _, _, _) in AGENTS {
                if let Some(path) = builtin(&home, label) {
                    let key = path_key(&path);
                    if key != shared {
                        dedicated.entry(key).or_insert(label);
                    }
                }
            }
            settings.custom.retain(|dir| {
                let Some(&label) = dedicated.get(&path_key(dir)) else {
                    return true;
                };
                if check_root(dir).is_err() {
                    return true;
                }
                let old = custom_id(dir);
                if let Some(enabled) = &mut settings.enabled {
                    if enabled.remove(&old) {
                        enabled.insert(label.to_owned());
                    }
                }
                previous_labels.insert(label.to_owned(), old);
                false
            });
        }
        Self {
            home,
            settings,
            detected,
            previous_labels,
        }
    }
    fn paths(&self) -> Vec<(String, Option<PathBuf>, bool)> {
        std::iter::once(SHARED)
            .chain(AGENTS.iter().map(|a| a.0))
            .map(|label| (label.to_owned(), builtin(&self.home, label), false))
            .chain(
                self.settings
                    .custom
                    .iter()
                    .map(|p| (custom_id(p), Some(p.clone()), true)),
            )
            .collect()
    }
    fn enabled(&self, label: &str) -> bool {
        label == SHARED
            || self
                .settings
                .enabled
                .as_ref()
                .unwrap_or(&self.detected)
                .contains(label)
    }
    fn list(&self) -> Vec<InstallTarget> {
        let shared = path_key(&self.home.join(".agents/skills"));
        self.paths()
            .into_iter()
            .map(|(label, path, custom)| InstallTarget {
                enabled: path.is_some() && self.enabled(&label),
                previous_label: self.previous_labels.get(&label).cloned(),
                uses_shared: label != SHARED
                    && path.as_ref().is_some_and(|p| path_key(p) == shared),

                detected: self.detected.contains(&label),
                shared: label == SHARED,
                name: if custom {
                    path.as_deref().map(custom_name)
                } else {
                    AGENTS.iter().find(|a| a.0 == label).map(|a| a.2.to_owned())
                },
                path: path
                    .as_deref()
                    .map(|p| display(&self.home, p))
                    .unwrap_or_default(),
                label,
                custom,
            })
            .collect()
    }
    fn save(
        &mut self,
        data: &Path,
        enabled: Vec<String>,
        custom: Vec<String>,

        picked: &BTreeMap<String, PathBuf>,
    ) -> Result<(), String> {
        let mut known: BTreeMap<_, _> = self
            .settings
            .custom
            .iter()
            .map(|p| (custom_id(p), p.clone()))
            .collect();
        known.extend(picked.clone());
        let mut chosen = Vec::new();
        for id in custom {
            let dir = known.remove(&id).ok_or("请重新选择自定义目录")?;
            if !self.settings.custom.contains(&dir) {
                validate_custom(&self.home, &dir, &chosen)?;
                check_root(&dir)?;
            }
            chosen.push(dir);
        }
        let mut allowed: HashSet<String> = AGENTS.iter().map(|a| a.0.to_owned()).collect();
        allowed.extend(chosen.iter().map(|p| custom_id(p)));
        if !enabled.iter().all(|key| allowed.contains(key)) {
            return Err("Agent 已变更，请重新打开设置".into());
        }
        let next = Preferences {
            enabled: Some(enabled.into_iter().collect()),
            custom: chosen,
            folders: BTreeMap::new(),
        };
        let _lock = ai::lock_file(data, "agents.lock")?;
        ai::write_json(data, FILE, &next)?;
        self.settings = next;
        self.previous_labels.clear();
        Ok(())
    }

    pub(super) fn resolve(&self, labels: &[String]) -> Result<Vec<PathBuf>, String> {
        let shared = path_key(&self.home.join(".agents/skills"));
        let mut wanted: HashSet<_> = labels.iter().map(String::as_str).collect();
        let mut roots = Vec::new();
        let mut missing = Vec::new();
        let mut unique = HashSet::new();
        for (label, root, custom) in self.paths() {
            if label == SHARED || !self.enabled(&label) || !wanted.remove(label.as_str()) {
                continue;
            }
            let root = root.ok_or("请先为该 Agent 选择技能目录")?;
            if path_key(&root) == shared
                || dunce::canonicalize(&root).is_ok_and(|actual| path_key(&actual) == shared)
            {
                continue;
            }
            if excluded(&root) || !root.is_absolute() {
                return Err("目标目录不可用".into());
            }
            if custom || self.previous_labels.contains_key(&label) {
                check_root(&root)?;
            } else {
                validate_ancestors(&root)?;
                if !root.exists() {
                    missing.push(root.clone());
                }
            }
            if unique.insert(path_key(&root)) {
                roots.push(root);
            }
        }
        if !wanted.is_empty() {
            return Err("所选 Agent 未启用或已变更，请重新打开安装窗口".into());
        }
        for root in missing {
            ensure_root(&root)?;
        }
        Ok(roots)
    }
}

fn validate_custom(home: &Path, dir: &Path, others: &[PathBuf]) -> Result<(), String> {
    let key = path_key(dir);
    if !dir.is_absolute()
        || dir.parent().is_none()
        || excluded(dir)
        || path_key(home).starts_with(&key)
        || dir.join("SKILL.md").is_file()
        || dir.to_str().is_none()
    {
        return Err("请选择专门存放多个技能的目录".into());
    }
    for path in std::iter::once(SHARED)
        .chain(AGENTS.iter().map(|a| a.0))
        .filter_map(|label| builtin(home, label))
        .chain(others.iter().cloned())
    {
        let other = path_key(&path);
        if key.starts_with(&other) || other.starts_with(&key) {
            return Err(format!("目录重复或相互包含：{}", path.display()));
        }
    }
    Ok(())
}

pub(super) fn check_root(root: &Path) -> Result<(), String> {
    if fs::symlink_metadata(root).is_ok_and(|m| m.is_dir())
        && dunce::canonicalize(root).is_ok_and(|actual| path_key(&actual) == path_key(root))
    {
        Ok(())
    } else {
        Err(format!("目录不可用或已被重定向：{}", root.display()))
    }
}
fn validate_ancestors(root: &Path) -> Result<(), String> {
    for parent in root.ancestors() {
        match fs::symlink_metadata(parent) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            _ => return check_root(parent),
        }
    }
    Err("找不到目标目录的上级目录".into())
}
fn ensure_root(root: &Path) -> Result<(), String> {
    if let Err(e) = fs::symlink_metadata(root) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e.to_string());
        }
        let parent = root.parent().ok_or("无效目录")?;
        ensure_root(parent)?;
        fs::create_dir(root).map_err(|e| format!("无法创建 {}：{e}", root.display()))?;
    }
    check_root(root)
}

pub(super) fn resolve(data: &Path, labels: &[String]) -> Result<Vec<PathBuf>, String> {
    if labels.is_empty() {
        return Ok(vec![]);
    }
    Registry::load(data, false)?.resolve(labels)
}

#[cfg(test)]
pub(super) fn test_roots(home: &Path, labels: &[String]) -> Result<Vec<PathBuf>, String> {
    Registry::new(
        dunce::canonicalize(home).unwrap(),
        Preferences::default(),
        AGENTS.iter().map(|v| v.0.to_owned()).collect(),
    )
    .resolve(labels)
}

pub(crate) fn additional_roots() -> Result<Vec<(PathBuf, String)>, String> {
    let prefs: Preferences = ai::read_json(&ai::data_dir()?, FILE)?;
    let home = home_dir()?;
    let shared = path_key(&home.join(".agents/skills"));
    // Include OS-specific locations outside the dot-directory inventory, even if disabled.
    let mut extra: Vec<_> = AGENTS
        .iter()
        .filter_map(|(id, _, _, _)| {
            let path = builtin(&home, id)?;
            (path != home.join(id).join("skills")
                && path_key(&path) != shared
                && check_root(&path).is_ok())
            .then(|| (path, (*id).to_owned()))
        })
        .collect();
    extra.extend(legacy_roots(&home).filter(|(path, _)| check_root(path).is_ok()));
    extra.extend(
        prefs
            .custom
            .into_iter()
            .chain(prefs.folders.into_values())
            .filter(|p| check_root(p).is_ok() && validate_custom(&home, p, &[]).is_ok())
            .map(|p| {
                let name = custom_name(&p);
                (p, name)
            }),
    );
    Ok(extra)
}

#[tauri::command]
pub async fn list_install_targets() -> Result<Vec<InstallTarget>, String> {
    spawn_blocking(|| Ok(Registry::load(&ai::data_dir()?, true)?.list()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn pick_agent_directory(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Option<InstallTarget>, String> {
    let Some(selected) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择存放技能的目录")
        .pick_folder()
        .await
    else {
        return Ok(None);
    };
    let home = home_dir()?;
    let dir = selected.path();
    check_root(dir)?;
    validate_custom(&home, dir, &[])?;
    let label = custom_id(dir);
    session
        .agent_folders
        .lock()
        .map_err(|e| e.to_string())?
        .insert(label.clone(), dir.to_owned());
    Ok(Some(InstallTarget {
        previous_label: None,
        uses_shared: false,
        path: display(&home, dir),
        name: Some(custom_name(dir)),
        label,
        custom: true,
        enabled: true,
        detected: false,
        shared: false,
    }))
}

#[tauri::command]
pub async fn save_agents(
    session: State<'_, Session>,
    enabled: Vec<String>,
    custom: Vec<String>,
) -> Result<(), String> {
    let picked = session
        .agent_folders
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    spawn_blocking(move || {
        let data = ai::data_dir()?;
        Registry::load(&data, false)?.save(&data, enabled, custom, &picked)
    })
    .await
    .map_err(|e| e.to_string())??;
    session
        .agent_folders
        .lock()
        .map_err(|e| e.to_string())?
        .clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(home: &Path) -> Registry {
        Registry::new(
            dunce::canonicalize(home).unwrap(),
            Preferences::default(),
            HashSet::from([".cursor".into()]),
        )
    }

    #[test]
    fn catalog_has_one_canonical_target_and_distinct_link_destinations() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = fixture(temp.path());
        r.detected = AGENTS.iter().map(|a| a.0.to_owned()).collect();
        assert_eq!(r.detected.len(), AGENTS.len());
        let targets = r.list();
        assert_eq!(targets.len(), 75);
        assert!(targets.iter().all(|t| t.enabled && !t.path.is_empty()));
        assert_eq!(targets.iter().filter(|t| t.shared).count(), 1);
        let readers: Vec<_> = targets.iter().filter(|t| t.uses_shared).collect();
        assert_eq!(readers.len(), 51);
        assert!(readers.iter().all(|t| t.path == "~/.agents/skills/"));
        let dedicated: HashSet<_> = targets
            .iter()
            .filter(|t| !t.shared && !t.uses_shared)
            .map(|t| &t.path)
            .collect();
        assert_eq!(dedicated.len(), 23);
        let ids = readers.iter().map(|t| t.label.clone()).collect::<Vec<_>>();
        assert!(r.resolve(&ids).unwrap().is_empty());
        assert_eq!(fs::read_dir(&r.home).unwrap().count(), 0);
    }

    #[test]
    fn existing_custom_paths_become_dedicated_targets_without_touching_skills() {
        let temp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(temp.path()).unwrap();
        let claude = home.join(".claude/skills");
        let codebuddy = home.join(".codebuddy/skills");
        let unrelated = home.join("project/.claude/skills");
        for path in [&claude, &codebuddy, &unrelated] {
            fs::create_dir_all(path).unwrap();
        }
        fs::write(claude.join("keep"), "existing").unwrap();
        let old = custom_id(&claude);
        let settings = Preferences {
            enabled: Some(HashSet::from([old.clone(), custom_id(&unrelated)])),
            custom: vec![claude.clone(), codebuddy, unrelated.clone()],
            ..Default::default()
        };
        let mut r = Registry::new(home.clone(), settings, HashSet::from([".codebuddy".into()]));
        let list = r.list();
        assert_eq!(list.iter().filter(|t| t.custom).count(), 1);
        assert_eq!(
            list.iter()
                .filter(|t| t.path == "~/.claude/skills/")
                .count(),
            1
        );
        let target = list.iter().find(|t| t.label == ".claude").unwrap();
        assert!(target.enabled);
        assert_eq!(target.previous_label.as_ref(), Some(&old));
        assert!(
            !list
                .iter()
                .find(|t| t.label == ".codebuddy")
                .unwrap()
                .enabled
        );
        assert_eq!(
            r.resolve(&[".claude".into()]).unwrap(),
            vec![claude.clone()]
        );
        assert!(!home.join(FILE).exists());
        r.save(
            &home,
            vec![".claude".into(), custom_id(&unrelated)],
            vec![custom_id(&unrelated)],
            &BTreeMap::new(),
        )
        .unwrap();
        let saved: Preferences = ai::read_json(&home, FILE).unwrap();
        assert_eq!(saved.custom, vec![unrelated]);
        assert!(!saved.enabled.unwrap().contains(&old));
        assert_eq!(fs::read_to_string(claude.join("keep")).unwrap(), "existing");
    }

    #[test]
    fn previous_bindings_become_custom_and_old_shared_selections_create_no_links() {
        let temp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(temp.path()).unwrap();
        let project = home.join("demo/.agents/skills");
        fs::create_dir_all(&project).unwrap();
        let settings = Preferences {
            enabled: Some(HashSet::from([
                ".replit".into(),
                ".warp".into(),
                ".codex".into(),
            ])),
            folders: BTreeMap::from([(".replit".into(), project.clone())]),
            ..Default::default()
        };
        let mut r = Registry::new(home.clone(), settings, HashSet::new());
        let list = r.list();
        let t = list.iter().find(|t| t.custom).unwrap();
        assert!(t.enabled);
        assert_eq!(t.previous_label.as_deref(), Some(".replit"));
        assert!(!list.iter().any(|v| v.label == ".replit"));
        assert_eq!(
            r.resolve(&[".warp".into(), t.label.clone(), ".codex".into()])
                .unwrap(),
            vec![project.clone()]
        );
        assert!(!home.join(".codex").exists());
        assert!(!home.join(".warp").exists());
        r.save(
            &home,
            vec![t.label.clone()],
            vec![t.label.clone()],
            &BTreeMap::new(),
        )
        .unwrap();
        let saved: Preferences = ai::read_json(&home, FILE).unwrap();
        assert!(saved.folders.is_empty());
        assert_eq!(saved.custom, vec![project]);
    }

    #[test]
    fn settings_survive_detection_and_prevent_unselected_writes() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = fixture(temp.path());
        fs::create_dir_all(r.home.join(".claude/skills")).unwrap();
        fs::create_dir_all(r.home.join(".obsolete/skills")).unwrap();
        let names: Vec<_> = r
            .list()
            .into_iter()
            .filter(|t| t.enabled)
            .map(|t| t.label)
            .collect();
        assert_eq!(names, [".agents", ".cursor"]);
        assert!(!r.home.join(".agents").exists());
        assert!(!r.home.join(".cursor").exists());
        assert!(r.resolve(&[".cursor".into(), ".obsolete".into()]).is_err());
        assert!(!r.home.join(".cursor").exists());
        r.save(
            temp.path(),
            vec![".claude".into()],
            vec![],
            &BTreeMap::new(),
        )
        .unwrap();
        let mut restored = fixture(temp.path());
        restored.settings = ai::read_json(temp.path(), FILE).unwrap();
        assert!(!restored.enabled(".cursor"));
        assert!(restored.resolve(&[".cursor".into()]).is_err());
        assert_eq!(
            restored.resolve(&[".claude".into()]).unwrap(),
            vec![r.home.join(".claude/skills")]
        );
        assert!(!restored.list().iter().any(|a| a.label == ".obsolete"));
        assert!(restored.resolve(&[".agents".into()]).is_err());
        restored
            .save(temp.path(), vec![], vec![], &BTreeMap::new())
            .unwrap();
        assert_eq!(restored.list().iter().filter(|a| a.enabled).count(), 1);
    }
    #[test]
    fn only_picked_custom_paths_can_be_enabled_and_removal_keeps_files() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = fixture(temp.path());
        let folder = r.home.join("demo/skills");
        fs::create_dir_all(folder.join("readme")).unwrap();
        fs::write(folder.join("readme/SKILL.md"), "demo").unwrap();
        let id = custom_id(&folder);
        let ids = vec![id.clone()];
        assert!(r
            .save(temp.path(), ids.clone(), ids.clone(), &BTreeMap::new())
            .is_err());
        let picked = BTreeMap::from([(id.clone(), folder.clone())]);
        r.save(temp.path(), ids.clone(), ids.clone(), &picked)
            .unwrap();
        let roots = r.resolve(&ids).unwrap();
        assert_eq!(roots, vec![folder.clone()]);
        super::super::write::install_to(
            &r.home,
            temp.path(),
            &[super::super::tests::sample("linked")],
            &roots,
        )
        .unwrap();
        assert!(folder.join("linked/SKILL.md").is_file());
        assert!(validate_custom(&r.home, &folder, &r.settings.custom).is_err());
        assert!(validate_custom(&r.home, &r.home.join(".agents/skills"), &[]).is_err());
        let report =
            crate::inventory::scan_with_roots(&r.home, &[(folder.clone(), custom_name(&folder))]);
        assert!(report.skills.iter().any(|s| s.name == "readme"));
        r.save(temp.path(), vec![], vec![], &picked).unwrap();
        assert!(r.resolve(&ids).is_err());
        assert!(folder.join("readme/SKILL.md").exists());
        assert!(folder.join("linked/SKILL.md").exists());
    }
    #[test]
    fn missing_or_redirected_custom_directory_is_not_recreated() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = fixture(temp.path());
        let folder = r.home.join("old");
        let id = custom_id(&folder);
        r.settings = Preferences {
            enabled: Some(HashSet::from([id.clone()])),
            custom: vec![folder.clone()],
            folders: BTreeMap::new(),
        };
        let ids = vec![id];
        assert!(r.resolve(&ids).is_err());
        assert!(!folder.exists());
        let other = r.home.join("other");
        fs::create_dir(&other).unwrap();
        crate::link_test_directory(&folder, &other);
        assert!(r.resolve(&ids).is_err());
    }
}
