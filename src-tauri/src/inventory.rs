use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    env, fs, io,
    io::Read,
    path::{Path, PathBuf},
};

const EXCLUDED: &[&str] = &[
    ".system",
    ".git",
    "node_modules",
    "__pycache__",
    ".skills-manager-trash",
    ".skills-manager-tmp",
    "trash",
    ".trash",
    "cache",
    ".cache",
    "plugins",
    ".plugins",
];
const MAX_DOCUMENT: u64 = 2 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub directory: PathBuf,
    pub target: PathBuf,
    pub linked: bool,
    pub root: PathBuf,
    pub label: String,
    pub description: String,
    pub body: String,
    pub digest: String,
    pub repository: Option<String>,
    pub version: Option<String>,
    /// Name of the `.skill-lock.json` entry whose upstream hash can be checked.
    pub lock_name: Option<String>,
    pub modified_at: Option<u64>,
    pub installed_at: Option<u64>,
    pub has_update_backup: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub skills: Vec<Skill>,
    pub errors: Vec<String>,
}

#[cfg(not(windows))]
pub(crate) fn path_key(path: &Path) -> PathBuf {
    path.to_owned()
}

#[cfg(windows)]
pub(crate) fn path_key(path: &Path) -> PathBuf {
    path.to_string_lossy().replace('/', "\\").to_lowercase().into()
}

pub(crate) fn excluded(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy();
        EXCLUDED.iter().any(|skip| name.eq_ignore_ascii_case(skip))
    })
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Meta {
    pub repository: Option<String>,
    pub version: Option<String>,
}

fn version(fields: &serde_yaml::Value) -> Option<String> {
    [Some(fields), fields.get("metadata")]
        .into_iter()
        .flatten()
        .find_map(|map| {
            let value = map.get("version")?;
            let text = value.as_str().map(str::to_owned).or_else(|| match value {
                serde_yaml::Value::Number(number) => Some(number.to_string()),
                _ => None,
            })?;
            let text = text.trim();
            let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
            (!text.is_empty() && text.len() <= 32 && !text.contains(char::is_whitespace))
                .then(|| text.to_owned())
        })
}

pub(crate) fn document(text: &str) -> (Option<String>, String, String, Meta) {
    let normalized = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if let Some(front) = normalized.strip_prefix("---\n") {
        let mut offset = 0;
        for line in front.split_inclusive('\n') {
            if matches!(line.trim_end(), "---" | "...") {
                let fields = serde_yaml::from_str::<serde_yaml::Value>(&front[..offset]).ok();
                let field = |key: &str| fields.as_ref()?.get(key)?.as_str();
                let name = field("name").map(str::trim).filter(|name| !name.is_empty());
                return (
                    name.map(str::to_owned),
                    field("description").unwrap_or_default().to_owned(),
                    front[offset + line.len()..].trim_start().to_owned(),
                    Meta {
                        repository: fields.as_ref().and_then(crate::repository::declared),
                        version: fields.as_ref().and_then(version),
                    },
                );
            }
            offset += line.len();
        }
    }
    (None, String::new(), normalized, Meta::default())
}

pub fn read_document(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_DOCUMENT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_DOCUMENT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "文件超过 2 MiB 预览上限",
        ));
    }
    String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

impl Inventory {
    fn error(&mut self, path: &Path, error: impl std::fmt::Display) {
        self.errors.push(format!("{}：{}", path.display(), error));
    }

    fn visit(&mut self, path: &Path, root: &Path, label: &str, ancestors: &mut HashSet<PathBuf>) {
        if excluded(path) {
            return;
        }
        let target = match dunce::canonicalize(path) {
            Ok(target) => target,
            Err(error) => {
                self.error(path, error);
                return;
            }
        };
        let id = path_key(&target);
        if excluded(&target) || ancestors.contains(&id) {
            return;
        }
        let file = path.join("SKILL.md");
        match fs::metadata(&file) {
            Ok(metadata) if metadata.is_file() => {
                let directory_metadata = match fs::symlink_metadata(path) {
                    Ok(metadata) => metadata,
                    Err(error) => {
                        self.error(path, error);
                        return;
                    }
                };
                let ((name, description, body, meta), digest) = match read_document(&file) {
                    Ok(text) => {
                        let parsed = document(&text);
                        let digest = if parsed.2.trim().is_empty() {
                            String::new()
                        } else {
                            crate::ai::digest(&text)
                        };
                        (parsed, digest)
                    }
                    Err(error) => {
                        self.error(&file, &error);
                        (
                            (
                                None,
                                String::new(),
                                format!("无法预览此文件：{error}"),
                                Meta::default(),
                            ),
                            String::new(),
                        )
                    }
                };
                let name = name.unwrap_or_else(|| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                self.skills.push(Skill {
                    name,
                    directory: path.to_owned(),
                    linked: directory_metadata.file_type().is_symlink(),
                    target,
                    root: root.to_owned(),
                    label: label.to_owned(),
                    description,
                    body,
                    digest,
                    repository: meta.repository,
                    version: meta.version,
                    lock_name: None,
                    has_update_backup: false,
                    // Use the discovered directory itself so each source (including
                    // junctions) has its own timestamp. Editing SKILL.md must not reset it.
                    installed_at: directory_metadata.created().ok()
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|duration| duration.as_millis() as u64),
                    modified_at: metadata.modified().ok()
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|duration| duration.as_millis() as u64),
                });
                return;
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                self.error(&file, error);
                return;
            }
            _ => {}
        }
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) => {
                self.error(path, error);
                return;
            }
        };
        ancestors.insert(id.clone());
        for entry in entries {
            match entry {
                Ok(entry) => {
                    let child = entry.path();
                    if excluded(&child) {
                        continue;
                    }
                    match fs::metadata(&child) {
                        Ok(meta) if meta.is_dir() => self.visit(&child, root, label, ancestors),
                        Ok(_) => {}
                        Err(error) => self.error(&child, error),
                    }
                }
                Err(error) => self.error(path, error),
            }
        }
        ancestors.remove(&id);
    }
}

// Inventory stays independent of enabled installation targets. Look for skills directly
// under a dot directory or one level deeper, without walking projects or skills.
pub(crate) fn skill_roots(home: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let mut roots = BTreeMap::new();
    let mut add = |path: PathBuf, label: String| {
        if !excluded(&path) && path.is_dir() {
            roots.entry(path_key(&path)).or_insert((path, label));
        }
    };
    for entry in fs::read_dir(home)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') || excluded(&entry.path()) || !entry.path().is_dir() {
            continue;
        }
        add(entry.path().join("skills"), name.clone());
        // Do not enumerate a redirected directory or tool-internal stores.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(children) = fs::read_dir(entry.path()) else {
            continue;
        };
        for child in children.flatten() {
            if !child.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Ok(sub) = child.file_name().into_string() else {
                continue;
            };
            if sub.starts_with('.')
                || matches!(
                    sub.to_ascii_lowercase().as_str(),
                    "skills" | "memories" | "vendor_imports" | "tmp" | "backups"
                )
                || excluded(&child.path())
            {
                continue;
            }
            add(child.path().join("skills"), format!("{name}/{sub}"));
        }
    }
    for (var, relative) in [
        ("CODEX_HOME", "skills"),
        ("XDG_CONFIG_HOME", "opencode/skills"),
    ] {
        if let Some(base) = env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            add(base.join(relative), var.to_owned());
        }
    }
    Ok(roots.into_values().collect())
}

#[cfg(test)]
pub fn scan(home: &Path) -> Inventory {
    scan_with_roots(home, &[])
}

pub fn scan_with_roots(home: &Path, extra: &[(PathBuf, String)]) -> Inventory {
    let mut inventory = Inventory::default();
    match skill_roots(home) {
        Ok(roots) => {
            let mut visited = HashSet::new();
            for (root, label) in roots.iter().chain(extra) {
                if visited.insert(path_key(root)) {
                    inventory.visit(root, root, label, &mut HashSet::new());
                }
            }
        }
        Err(error) => inventory.error(home, error),
    }
    inventory
        .skills
        .sort_by_cached_key(|s| (s.name.to_lowercase(), path_key(&s.directory)));
    let mut discovered = HashSet::new();
    inventory
        .skills
        .retain(|s| discovered.insert(path_key(&s.directory)));
    let installed = crate::repository::installed(home);
    let managed = home.join(".agents/skills");
    for skill in &mut inventory.skills {
        let entry = [&skill.target, &skill.directory].into_iter().find_map(|path| {
            if path.parent() != Some(managed.as_path()) {
                return None;
            }
            installed.get_key_value(path.file_name()?.to_str()?)
        });
        skill.lock_name = entry
            .filter(|(_, entry)| entry.tracked.is_some())
            .map(|(name, _)| name.clone());
        // Replacing a managed directory changes its birth time. A newly added
        // agent link is still a separate installation with its own timestamp.
        if !skill.linked {
            if let Some((_, installed)) = entry {
                skill.installed_at = installed.installed_at.or(skill.installed_at);
                skill.has_update_backup = installed.has_update_backup;
            }
        }
        if skill.repository.is_none() {
            skill.repository = entry
                .map(|(_, entry)| entry.url.clone())
                .or_else(|| crate::repository::origin(&skill.target));
        }
    }
    inventory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_handles_crlf_bom_and_multiline_descriptions() {
        let text = "\u{feff}---\r\ndescription: >-\r\n  第一行\r\n  第二行\r\n---\r\n# 正文";
        assert_eq!(
            document(text),
            (None, "第一行 第二行".into(), "# 正文".into(), Meta::default())
        );
        assert_eq!(
            document("# 仅有正文"),
            (None, String::new(), "# 仅有正文".into(), Meta::default())
        );
    }

    #[test]
    fn versions_come_from_top_level_or_metadata_and_drop_the_v_prefix() {
        for (front, expected) in [
            ("version: 1.5.0", Some("1.5.0")),
            ("metadata:
  version: \"v1.6.1\"", Some("1.6.1")),
            ("metadata:
  version: 37", Some("37")),
            ("version: 1.2
metadata:
  version: 9", Some("1.2")),
            ("version: \"\"", None),
            ("version: not a version", None),
            ("name: x", None),
        ] {
            let text = format!("---
{front}
---
# 正文");
            assert_eq!(document(&text).3.version.as_deref(), expected, "{front}");
        }
    }

    #[test]
    fn distinct_entries_share_one_target_and_cycles_do_not_recurse() {
        let fixture = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(fixture.path()).unwrap().join("home");
        let original = home.join(".agents").join("skills").join("pdf");
        let cursor = home.join(".cursor").join("skills");
        let alias = cursor.join("pdf");
        for dir in [&original, &cursor, &home.join(".codex/skills")] {
            fs::create_dir_all(dir).unwrap();
        }
        for dir in [
            &original,
            &original.join("example"),
            &cursor.join(".system/builtin"),
        ] {
            fs::create_dir_all(dir).unwrap();
            fs::write(
                dir.join("SKILL.md"),
                "---\ndescription: 读取 PDF\n---\n# PDF",
            )
            .unwrap();
        }
        for (link, target) in [(&alias, &original), (&cursor.join("loop"), &cursor)] {
            crate::link_test_directory(link, target);
        }
        let report = scan(&home);
        let rows: Vec<_> = report
            .skills
            .iter()
            .filter(|s| s.root.starts_with(&home))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.iter().filter(|s| s.linked).count(), 1);
        assert_eq!(rows[0].target, rows[1].target);
        assert_eq!(rows[0].description, "读取 PDF");
        assert!(rows.iter().any(|s| s.directory == alias && s.linked));
        fs::remove_file(original.join("SKILL.md")).unwrap();
        fs::remove_file(original.join("example/SKILL.md")).unwrap();
        assert!(scan(&home)
            .skills
            .iter()
            .all(|s| !s.root.starts_with(&home)));
    }

    #[test]
    fn skill_inside_linked_root_is_an_actual_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let storage = fixture.path().join("storage");
        let root = fixture.path().join("skills");
        fs::create_dir_all(storage.join("pdf")).unwrap();
        fs::write(storage.join("pdf/SKILL.md"), "# PDF").unwrap();
        crate::link_test_directory(&root, &storage);

        let mut inventory = Inventory::default();
        inventory.visit(&root, &root, ".agents", &mut HashSet::new());
        assert!(inventory.errors.is_empty());
        assert_eq!(inventory.skills.len(), 1);
        let skill = &inventory.skills[0];
        assert!(!skill.linked);
        assert_eq!(skill.directory, root.join("pdf"));
        assert_eq!(skill.target, dunce::canonicalize(storage.join("pdf")).unwrap());
    }

    #[test]
    fn skill_names_use_frontmatter_name_or_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let skill = fixture.path().join("directory-alias");
        fs::create_dir_all(skill.join("agents")).unwrap();
        let file = skill.join("SKILL.md");
        let config = skill.join("agents/openai.yaml");
        let scan_one = || {
            let mut inventory = Inventory::default();
            inventory.visit(&skill, fixture.path(), ".agents", &mut HashSet::new());
            inventory.skills.pop().unwrap()
        };
        fs::write(&file, "# Skill").unwrap();
        assert_eq!(scan_one().name, "directory-alias");
        fs::write(
            &file,
            "---\nname: migrate-radix-to-base\n---\n# A different heading",
        )
        .unwrap();
        fs::write(&config, "interface:\n  display_name: 'ina-group 个人周报'").unwrap();
        let scanned = scan_one();
        assert_eq!(scanned.name, "migrate-radix-to-base");
    }

    #[test]
    fn installation_time_uses_directory_creation_and_survives_document_updates() {
        let fixture = tempfile::tempdir().unwrap();
        let skill = fixture.path().join("example");
        fs::create_dir(&skill).unwrap();
        let expected = fs::symlink_metadata(&skill).unwrap().created().ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64);
        let scan_one = || {
            let mut inventory = Inventory::default();
            inventory.visit(&skill, fixture.path(), ".agents", &mut HashSet::new());
            inventory.skills.pop().unwrap()
        };
        fs::write(skill.join("SKILL.md"), "# Original").unwrap();
        assert_eq!(scan_one().installed_at, expected);
        fs::write(skill.join("SKILL.md"), "# Updated").unwrap();
        assert_eq!(scan_one().installed_at, expected);
    }

    #[test]
    fn resolves_declared_installed_and_git_sources_but_ignores_body_links() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let skills = home.join(".agents/skills");
        for (name, text) in [
            (
                "declared",
                "---\nmetadata:\n  openclaw:\n    homepage: https://github.com/org/declared\n---\n",
            ),
            ("installed", "# copy"),
            ("checkout", "# local"),
            ("unknown", "See https://github.com/org/unrelated"),
        ] {
            let dir = skills.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), text).unwrap();
        }
        fs::write(
            home.join(".agents/.skill-lock.json"),
            r#"{"skills":{"installed":{"sourceType":"github","source":"org/install"}}}"#,
        )
        .unwrap();
        let git = skills.join("checkout/.git");
        fs::create_dir(&git).unwrap();
        fs::write(
            git.join("config"),
            "[remote \"origin\"]\nurl = git@github.com:org/checkout.git",
        )
        .unwrap();
        let report = scan(home);
        for (name, expected) in [
            ("declared", Some("https://github.com/org/declared")),
            ("installed", Some("https://github.com/org/install")),
            ("checkout", Some("https://github.com/org/checkout")),
            ("unknown", None),
        ] {
            assert_eq!(
                report
                    .skills
                    .iter()
                    .find(|s| s.directory == skills.join(name))
                    .unwrap()
                    .repository
                    .as_deref(),
                expected
            );
        }
    }

    #[test]
    fn scan_skips_skills_in_projects_and_parent_directories() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().join("home");
        let user_skill = home.join(".agents/skills/personal");
        for path in [
            &user_skill,
            &home.join("work/demo/.agents/skills/project-only"),
            &fixture.path().join(".agents/skills/parent-only"),
        ] {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join("SKILL.md"), "# Skill").unwrap();
        }
        let inventory = scan(&home);
        let discovered: Vec<_> = inventory
            .skills
            .iter()
            .filter(|s| s.directory.starts_with(fixture.path()))
            .map(|s| &s.directory)
            .collect();
        assert_eq!(discovered, vec![&user_skill]);
    }
}
