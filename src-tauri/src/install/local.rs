use super::{validate_name, validate_path, Asset, Package, MAX_BYTES, MAX_DOCUMENT, MAX_FILES};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufReader, Read},
    path::Path,
    sync::Arc,
};

const DOC: &str = "SKILL.md";
const MAX_ENTRIES: usize = MAX_FILES * 2; // Include directory records in traversal limits.
const MAX_DEPTH: usize = 48;

/// Keep an immutable snapshot. The installer must not reopen paths from the preview.
#[derive(Clone, Debug)]
pub(super) struct Local {
    pub(super) name: String,
    pub(super) description: String,
    pub(super) path: String,
    files: Arc<Vec<Asset>>,
}

impl Local {
    pub(super) fn preview(&self) -> Result<String, String> {
        document(&self.files).map(str::to_owned)
    }

    pub(super) fn prepare(&self) -> Result<Package, String> {
        Ok(Package {
            name: self.name.clone(),
            files: self.files.as_ref().clone(),
            source: None,
        })
    }
}

fn document(files: &[Asset]) -> Result<&str, String> {
    let doc = files
        .iter()
        .find(|f| f.path == DOC)
        .ok_or("缺少 SKILL.md")?;
    let text = std::str::from_utf8(&doc.bytes).map_err(|_| "SKILL.md 需要使用 UTF-8 编码")?;
    if text.contains('\0') || text.trim_start_matches('\u{feff}').trim().is_empty() {
        return Err("SKILL.md 为空或包含无效内容".into());
    }
    Ok(text)
}

fn ignored(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git"
            | "node_modules"
            | "__pycache__"
            | "__macosx"
            | ".ds_store"
            | "thumbs.db"
            | "desktop.ini"
            | ".skills-manager-tmp"
            | ".skills-manager-trash"
    )
}

fn metadata(path: &Path) -> Result<fs::Metadata, String> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    #[cfg(windows)]
    let reparse = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let reparse = false;
    if reparse || (!meta.is_file() && !meta.is_dir()) {
        return Err(format!("不能导入链接或特殊文件：{}", path.display()));
    }
    Ok(meta)
}

fn check_count(count: usize) -> Result<(), String> {
    if count > MAX_ENTRIES {
        return Err(format!("所选来源的文件和目录合计不能超过 {MAX_ENTRIES} 项"));
    }
    Ok(())
}

fn walk(
    dir: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, bool>,
    count: &mut usize,
) -> Result<(), String> {
    if prefix.matches('/').count() >= MAX_DEPTH {
        return Err("所选文件夹的目录层级过深".into());
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("无法读取 {}：{e}", dir.display()))? {
        *count += 1;
        check_count(*count)?;
        let entry = entry.map_err(|e| format!("无法读取目录项：{e}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "文件名无法识别")?;
        if ignored(&name) {
            continue;
        }
        let path = entry.path();
        let relative = format!("{prefix}{name}");
        validate_path(&relative)?;
        let meta = metadata(&path)?;
        if meta.is_dir() {
            walk(&path, &format!("{relative}/"), files, count)?;
        } else {
            #[cfg(unix)]
            let executable =
                std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let executable = false;
            files.insert(relative, executable);
        }
    }
    Ok(())
}

fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    // The size advertised by a ZIP entry cannot be trusted.
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取文件失败：{e}"))?;
    if bytes.len() > limit {
        return Err("所选技能总大小不能超过 32 MiB，单个 SKILL.md 不能超过 2 MiB".into());
    }
    Ok(bytes)
}

// Index first so unrelated files outside a skill are never read or unpacked.
// As in inventory::visit, the first SKILL.md on a path owns its entire subtree.
fn collect<T>(
    entries: BTreeMap<String, T>,
    fallback: &str,
    mut load: impl FnMut(&str, T, usize) -> Result<(Vec<u8>, bool), String>,
) -> Result<Vec<Local>, String> {
    let mut groups: BTreeMap<String, Vec<Asset>> = BTreeMap::new();
    for path in entries.keys() {
        if path == DOC || path.ends_with("/SKILL.md") {
            groups.insert(path[..path.len() - DOC.len()].to_owned(), Vec::new());
        }
    }
    if groups.is_empty() {
        return Err("未找到 SKILL.md，请选择技能文件夹或包含技能的 ZIP 文件".into());
    }
    let mut remaining = MAX_BYTES;
    let mut seen = HashSet::new();
    for (path, entry) in entries {
        let Some(prefix) = std::iter::once("")
            .chain(path.match_indices('/').map(|(i, _)| &path[..=i]))
            .find(|root| groups.contains_key(*root))
        else {
            continue;
        };
        let relative = &path[prefix.len()..];
        if !seen.insert(path.to_lowercase()) {
            return Err(format!("存在重名文件：{path}"));
        }
        if seen.len() > MAX_FILES {
            return Err(format!("所选技能的文件合计不能超过 {MAX_FILES} 个"));
        }
        let limit = if relative == DOC {
            remaining.min(MAX_DOCUMENT)
        } else {
            remaining
        };
        let (bytes, executable) = load(&path, entry, limit).map_err(|e| format!("{path}：{e}"))?;
        remaining -= bytes.len();
        groups.get_mut(prefix).unwrap().push(Asset {
            path: relative.to_owned(),
            bytes,
            executable,
        });
    }
    groups
        .into_iter()
        .filter(|(_, files)| !files.is_empty())
        .map(|(prefix, files)| {
            let root = prefix.trim_end_matches('/');
            let (name, description, _, _) = crate::inventory::document(document(&files)?);
            let name = name.unwrap_or_else(|| {
                if root.is_empty() {
                    fallback
                } else {
                    root.rsplit('/').next().unwrap()
                }
                .to_owned()
            });
            validate_name(&name)?;
            Ok(Local {
                name,
                description,
                path: root.to_owned(),
                files: Arc::new(files),
            })
        })
        .collect()
}

fn zip_error(error: zip::result::ZipError) -> String {
    format!("无法读取 ZIP 文件：{error}")
}

fn archive(path: &Path) -> Result<Vec<Local>, String> {
    let zip = fs::File::open(path).map_err(|e| format!("无法打开 ZIP 文件：{e}"))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(zip)).map_err(zip_error)?;
    check_count(zip.len())?;
    if zip.has_duplicate_names() || zip.has_overlapping_entries().map_err(zip_error)? {
        return Err("ZIP 中存在重复文件名或重叠条目".into());
    }
    let mut entries = BTreeMap::new();
    for i in 0..zip.len() {
        let item = zip.by_index_data(i).map_err(zip_error)?;
        let name = item.name().map_err(zip_error)?;
        let mode = item.unix_mode().unwrap_or_default();
        // Reject Unix special files and the Windows reparse point attribute.
        if item.is_symlink()
            || !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000)
            || item.external_attributes() & 0x400 != 0
        {
            return Err(format!("ZIP 包含链接或特殊文件：{name}"));
        }
        let name = name.strip_prefix("./").unwrap_or(&name);
        if name.is_empty() && item.is_dir() {
            continue;
        }
        let name = name.strip_suffix('/').unwrap_or(name);
        if name.split('/').count() > MAX_DEPTH {
            return Err("ZIP 文件的目录层级过深".into());
        }
        if name.split('/').any(ignored) {
            // Do not pass ignored paths (including .git) to the installer's path
            // validator: they are never unpacked or used to access local files.
            continue;
        }
        validate_path(name)?;
        if item.is_dir() {
            continue;
        }
        if entries.insert(name.to_owned(), i).is_some() {
            return Err(format!("ZIP 中存在重复路径：{name}"));
        }
    }
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    collect(entries, fallback, |_, index, limit| {
        let item = zip.by_index(index).map_err(zip_error)?;
        let executable = item.unix_mode().unwrap_or_default() & 0o111 != 0;
        let expected = item.size();
        let bytes = read_limited(item, limit)?;
        if bytes.len() as u64 != expected {
            return Err("ZIP 条目大小与实际内容不一致".into());
        }
        Ok((bytes, executable))
    })
}

pub(super) fn discover(path: &Path) -> Result<Vec<Local>, String> {
    let meta = metadata(path)?;
    if meta.is_dir() {
        let root = dunce::canonicalize(path).map_err(|e| format!("无法定位技能目录：{e}"))?;
        let mut files = BTreeMap::new();
        walk(&root, "", &mut files, &mut 0)?;
        let fallback = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        collect(files, fallback, |relative, executable, limit| {
            let child = root.join(relative);
            if !metadata(&child)?.is_file()
                || dunce::canonicalize(&child).as_ref().ok() != Some(&child)
            {
                return Err("本地文件已变化，请重新选择文件夹".into());
            }
            let file = fs::File::open(&child).map_err(|e| format!("无法打开文件：{e}"))?;
            Ok((read_limited(file, limit)?, executable))
        })
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        if meta.len() > MAX_BYTES as u64 {
            return Err("ZIP 文件不能超过 32 MiB".into());
        }
        archive(path)
    } else {
        Err("请选择技能文件夹或 ZIP 压缩包".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = ZipWriter::new(fs::File::create(path).unwrap());
        for (name, bytes) in files {
            let options = SimpleFileOptions::default()
                .system(zip::System::Unix)
                .unix_permissions(0o755);
            writer.start_file(name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn folder_preview_and_install_use_the_same_full_snapshot() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("工具");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/SKILL.md"), "ignore").unwrap();
        fs::write(root.join("assets/sample.bin"), [0, 255, 1]).unwrap();
        let text = "\u{feff}---\r\nname: sample\r\ndescription: 示例技能\r\n---\r\n# 示例";
        fs::write(root.join(DOC), text).unwrap();
        let items = discover(&root).unwrap();
        assert_eq!(items.len(), 1);
        let local = &items[0];
        assert_eq!(local.name, "sample");
        assert_eq!(local.description, "示例技能");
        fs::write(root.join(DOC), "changed").unwrap();
        fs::write(root.join("assets/sample.bin"), "changed").unwrap();
        assert_eq!(local.preview().unwrap(), text);
        let package = local.prepare().unwrap();
        assert!(package.source.is_none());
        assert_eq!(package.files.len(), 2);
        assert_eq!(document(&package.files).unwrap(), text);
        let asset = package
            .files
            .iter()
            .find(|a| a.path == "assets/sample.bin")
            .unwrap();
        assert_eq!(asset.bytes, [0, 255, 1]);
    }

    #[test]
    fn zipped_collection_keeps_siblings_separate_and_preserves_permissions() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("collection.ZIP");
        write_zip(
            &path,
            &[
                ("repo/main/SKILL.md", b"# Main"),
                ("repo/main/scripts/run", b"example"),
                ("repo/other/SKILL.md", b"# Other"),
                ("repo/.git/config", b"ignore"),
                ("repo/main/.DS_Store", b"ignore"),
                ("__MACOSX/other/SKILL.md", b"ignore"),
                ("README.md", b"ignore"),
            ],
        );
        let items = discover(&path).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "main");
        assert_eq!(items[0].path, "repo/main");
        assert_eq!(items[1].name, "other");
        assert_eq!(items[1].prepare().unwrap().files.len(), 1);
        let pkg = items[0].prepare().unwrap();
        assert_eq!(pkg.files.len(), 2);
        assert!(pkg
            .files
            .iter()
            .any(|f| f.path == "scripts/run" && f.executable));
    }

    #[test]
    fn selected_zip_skill_installs_with_attachments_and_without_a_remote_lock() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().join("home");
        let data = fixture.path().join("app-data");
        fs::create_dir(&home).unwrap();
        let archive = fixture.path().join("design.zip");
        write_zip(
            &archive,
            &[
                ("bundle/a/SKILL.md", b"---\nname: palette\n---\n# Colors"),
                ("bundle/a/references/chart.bin", &[0, 7, 255]),
                ("bundle/b/SKILL.md", b"# Other"),
            ],
        );
        let listing = discover(&archive).unwrap();
        let package = listing[0].prepare().unwrap();
        let names = crate::install::write::install(&home, &data, &[package], &[]).unwrap();
        assert_eq!(names, ["palette"]);
        let root = home.join(".agents/skills");
        let doc = crate::inventory::read_document(&root.join("palette/SKILL.md")).unwrap();
        assert_eq!(doc, listing[0].preview().unwrap());
        assert_eq!(
            fs::read(root.join("palette/references/chart.bin")).unwrap(),
            [0, 7, 255]
        );
        assert!(!root.join("b").exists());
        assert!(!home.join(".agents/.skill-lock.json").exists());
    }

    #[test]
    fn zip_at_root_infers_name_and_rejects_invalid_documents() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("my-skill.zip");
        write_zip(&path, &[(DOC, b"# Example")]);
        assert_eq!(discover(&path).unwrap()[0].name, "my-skill");
        for invalid in [
            &b""[..],
            &[0, 5],
            &[255],
            b"---\nname: ../escape\n---\n# unsafe",
        ] {
            write_zip(&path, &[(DOC, invalid)]);
            assert!(discover(&path).is_err());
        }
        write_zip(&path, &[(DOC, &vec![b'x'; MAX_DOCUMENT + 1])]);
        assert!(discover(&path).is_err());
        write_zip(&path, &[("README.md", b"# Example")]);
        assert!(discover(&path).is_err());
    }

    #[test]
    fn rejects_unsafe_zip_paths_and_links() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("invalid.zip");
        for name in [
            "../target",
            "nested/../../file",
            "C:/abs",
            "/absolute",
            "skill.md",
        ] {
            write_zip(&path, &[(DOC, b"main"), (name, b"other")]);
            assert!(discover(&path).is_err(), "accepted {name}");
        }
        let mut writer = ZipWriter::new(fs::File::create(&path).unwrap());
        writer
            .start_file(DOC, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"main").unwrap();
        writer
            .add_symlink("linked", "../target", SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap();
        assert!(discover(&path).is_err());
    }

    #[test]
    fn rejects_linked_directories_and_bounds_total_read() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path().join("demo");
        let other = fixture.path().join("elsewhere");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(dir.join(DOC), "demo").unwrap();
        fs::write(other.join(DOC), "other").unwrap();
        crate::link_test_directory(&dir.join("link"), &other);
        assert!(discover(&dir).is_err());
        assert!(discover(&dir.join("link")).is_err());
        assert!(read_limited(&b"1234"[..], 3).is_err());
        assert!(check_count(MAX_ENTRIES + 1).is_err());
    }
}
