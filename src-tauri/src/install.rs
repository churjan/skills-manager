mod catalog;
mod detect;
mod local;
mod locations;
mod remote;
pub(crate) mod targets;
#[cfg(test)]
mod tests;
mod write;

use crate::{ai, inventory, repository_search::updates::APPLY_GATE, Session};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};
use tauri::{async_runtime::spawn_blocking, State, WebviewWindow};
use uuid::Uuid;

const MAX_FILES: usize = 1000;
const MAX_DOCUMENT: usize = 2 * 1024 * 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_BATCH_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug)]
struct Asset {
    path: String,
    bytes: Vec<u8>,
    executable: bool,
}

#[derive(Clone, Debug)]
struct Github {
    repo: String,
    folder: String,
    commit: String,
    tree: String,
    branch: Option<String>,
}

#[derive(Clone, Debug)]
struct Package {
    name: String,
    files: Vec<Asset>,
    source: Option<Github>,
}

// Apply the same portable component rules to archive members, remote paths and
// directories. Windows also reserves device names with extensions, e.g. NUL.txt.
fn valid_component(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let numbered = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !part.is_empty()
        && part.len() <= 255
        && !part.ends_with(['.', ' '])
        && !part.contains(['/', '\\', '<', '>', ':', '"', '|', '?', '*'])
        && !part.contains(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !numbered.is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
        && !part.eq_ignore_ascii_case(".git")
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.len() > 4096 || path.split('/').count() > 64 || !path.split('/').all(valid_component) {
        return Err(format!("文件路径无效或不安全：{path}"));
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), String> {
    if !valid_component(name)
        || name.starts_with('.')
        || name.trim() != name
        || inventory::excluded(Path::new(name))
    {
        return Err(format!("技能名称不可用：{name}"));
    }
    Ok(())
}

#[derive(Clone, Debug)]
enum Source {
    Local(local::Local),
    Remote(remote::Remote),
}

impl Source {
    fn name(&self) -> &str {
        match self {
            Self::Remote(s) => &s.name,
            Self::Local(s) => &s.name,
        }
    }
}

/// An opaque id only refers to a candidate from the most recent discovery.
/// The WebView cannot send arbitrary destinations, download URLs or lock records.
#[derive(Default)]
pub(crate) struct Catalog {
    generation: u64,
    entries: HashMap<String, Source>,
    installed: HashSet<String>,
}

impl Catalog {
    pub(crate) fn record_installed(&mut self, skills: &[inventory::Skill]) {
        self.installed = skills.iter().map(|s| s.name.to_lowercase()).collect();
    }

    fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.entries.clear();
        self.generation
    }

    fn candidate(&mut self, home: &Path, source: Source) -> Candidate {
        let id = Uuid::new_v4().to_string();
        let (repo, path, description) = match &source {
            Source::Local(s) => (String::new(), s.path.clone(), s.description.clone()),
            Source::Remote(s) => (s.repo.clone(), s.path.clone(), s.description.clone()),
        };
        let name = source.name().to_owned();
        let installed = self.installed.contains(&name.to_lowercase())
            || fs::symlink_metadata(home.join(".agents/skills").join(&name)).is_ok();
        self.entries.insert(id.clone(), source);
        Candidate {
            id,
            name,
            repo,
            path,
            description,
            installed,
        }
    }

    fn get(&self, id: &str) -> Result<Source, String> {
        self.entries
            .get(id)
            .cloned()
            .ok_or_else(|| "技能列表已变化，请重新加载".into())
    }

    fn selection(&self, ids: &[String]) -> Result<Vec<Source>, String> {
        if !(1..=100).contains(&ids.len()) {
            return Err("一次请选择 1 至 100 个技能".into());
        }
        let mut names = HashSet::new();
        ids.iter()
            .map(|id| {
                let source = self.get(id)?;
                let name = source.name().to_lowercase();
                if self.installed.contains(&name) {
                    return Err(format!("{name} 已安装，请刷新后重试"));
                }
                if !names.insert(name.clone()) {
                    return Err(format!("不能同时安装多个同名技能：{name}"));
                }
                Ok(source)
            })
            .collect()
    }
}

#[derive(Serialize)]
pub(crate) struct Candidate {
    id: String,
    name: String,
    description: String,
    repo: String,
    path: String,
    installed: bool,
}

#[derive(Default, Serialize)]
pub(crate) struct Results {
    repo: String,
    branch: String,
    branches: Vec<String>,
    pinned: bool,
    skills: Vec<Candidate>,
}

#[tauri::command]
pub fn clear_install_skills(session: State<'_, Session>) -> Result<(), String> {
    session.installs.lock().map_err(|e| e.to_string())?.begin();
    Ok(())
}

#[tauri::command]
pub async fn pick_install_source(
    window: WebviewWindow,
    folder: bool,
) -> Result<Option<String>, String> {
    let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
    let file = if folder {
        dialog.set_title("选择技能文件夹").pick_folder().await
    } else {
        dialog
            .set_title("选择 ZIP 文件")
            .add_filter("ZIP", &["zip"])
            .pick_file()
            .await
    };
    file.map(|f| {
        f.path()
            .to_str()
            .map(str::to_owned)
            .ok_or("无法识别所选文件路径".into())
    })
    .transpose()
}

#[tauri::command]
pub async fn discover_install_skills(
    session: State<'_, Session>,
    kind: String,
    input: String,
    branch: Option<String>,
) -> Result<Results, String> {
    let generation = session.installs.lock().map_err(|e| e.to_string())?.begin();
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let mut result = Results::default();
    let sources: Vec<Source> = match kind.as_str() {
        "online" => remote::search(input.trim())
            .await?
            .into_iter()
            .map(Source::Remote)
            .collect(),
        "github" => {
            let discovery = remote::discover(input.trim(), branch.as_deref()).await?;
            result.repo = discovery.repo;
            result.branches = discovery.branches;
            result.branch = discovery.branch;
            result.pinned = discovery.pinned;
            discovery.skills.into_iter().map(Source::Remote).collect()
        }
        "local" => spawn_blocking(move || local::discover(Path::new(&input)))
            .await
            .map_err(|e| e.to_string())??
            .into_iter()
            .map(Source::Local)
            .collect(),
        _ => return Err("未知安装来源".into()),
    };
    let mut catalog = session.installs.lock().map_err(|e| e.to_string())?;
    if generation != catalog.generation {
        return Err("已切换安装来源".into());
    }
    for source in sources {
        validate_name(source.name())?;
        result.skills.push(catalog.candidate(&home, source));
    }
    Ok(result)
}

#[tauri::command]
pub async fn preview_install_skill(
    session: State<'_, Session>,
    id: String,
) -> Result<String, String> {
    let mut source = session
        .installs
        .lock()
        .map_err(|e| e.to_string())?
        .get(&id)?;
    let document = match &mut source {
        Source::Local(s) => s.preview()?,
        Source::Remote(s) => s.preview().await?,
    };
    // Retain the exact commit resolved while previewing a search result.
    let mut catalog = session.installs.lock().map_err(|e| e.to_string())?;
    let entry = catalog.entries.get_mut(&id).ok_or("技能列表已变化")?;
    *entry = source;
    Ok(document)
}

async fn prepare(sources: Vec<Source>) -> Result<Vec<Package>, String> {
    let mut packages = Vec::new();
    let mut size = 0;
    for mut source in sources {
        let package = match &mut source {
            Source::Local(s) => s.prepare(),
            Source::Remote(s) => s.prepare().await,
        }
        .map_err(|e| format!("{}：{e}", source.name()))?;
        if source.name() != package.name {
            return Err(format!(
                "解析到的技能名称与所选名称不一致：{}",
                source.name()
            ));
        }
        size += package.files.iter().map(|f| f.bytes.len()).sum::<usize>();
        if size > MAX_BATCH_BYTES {
            return Err("本次安装超过 128 MiB，请分批安装".into());
        }
        packages.push(package);
    }
    Ok(packages)
}

#[tauri::command]
pub async fn install_skills(
    session: State<'_, Session>,
    ids: Vec<String>,
    agents: Vec<String>,
) -> Result<Vec<String>, String> {
    let home = dirs::home_dir().ok_or("无法定位用户目录")?;
    let data = ai::data_dir()?;
    let sources = session
        .installs
        .lock()
        .map_err(|e| e.to_string())?
        .selection(&ids)?;
    let packages = prepare(sources).await?;
    let _gate = APPLY_GATE.lock().await;
    let names = spawn_blocking(move || {
        let roots = targets::resolve(&data, &agents)?;
        write::install_to(&home, &data, &packages, &roots)
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(mut catalog) = session.installs.lock() {
        catalog
            .installed
            .extend(names.iter().map(|s| s.to_lowercase()));
        catalog.entries.clear();
    }
    Ok(names)
}
