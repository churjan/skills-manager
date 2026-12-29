use super::{targets, validate_name, validate_path, Package, MAX_BYTES, MAX_DOCUMENT, MAX_FILES};
use crate::{
    ai, delete,
    repository_search::updates::{format_utc_timestamp, protection::ensure_directory},
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const LOCK: &str = ".skill-lock.json";

fn vacant(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("无法检查 {}：{e}", path.display())),
        Ok(_) => Err(format!("{} 已存在，未覆盖原有内容", path.display())),
    }
}

fn stage(pkg: &Package, dir: &Path) -> Result<(), String> {
    if pkg.files.len() > MAX_FILES
        || pkg.files.iter().map(|f| f.bytes.len()).sum::<usize>() > MAX_BYTES
    {
        return Err(format!("{} 超过单个技能的大小或文件数量限制", pkg.name));
    }
    let doc = pkg
        .files
        .iter()
        .find(|f| f.path == "SKILL.md")
        .ok_or("缺少 SKILL.md")?;
    let text = std::str::from_utf8(&doc.bytes).map_err(|_| "SKILL.md 需要使用 UTF-8 编码")?;
    if text.len() > MAX_DOCUMENT
        || text.trim_start_matches('\u{feff}').trim().is_empty()
        || text.contains('\0')
    {
        return Err("SKILL.md 为空、超过 2 MiB 或内容无效".into());
    }
    fs::create_dir(dir).map_err(|e| format!("无法创建暂存目录：{e}"))?;
    let mut seen = HashSet::new();
    for file in &pkg.files {
        validate_path(&file.path)?;
        if !seen.insert(file.path.to_lowercase()) {
            return Err(format!("文件名冲突：{}", file.path));
        }
        let path = dir.join(&file.path);
        let write = || -> io::Result<()> {
            fs::create_dir_all(path.parent().unwrap())?;
            let mut output = fs::File::create_new(&path)?;
            output.write_all(&file.bytes)?;
            if file.executable {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    output.set_permissions(fs::Permissions::from_mode(0o755))?;
                }
            }
            Ok(())
        };
        write().map_err(|e| format!("无法写入 {}：{e}", file.path))?;
    }
    Ok(())
}

fn read_lock(agents: &Path) -> Result<Option<Value>, String> {
    match fs::symlink_metadata(agents.join(LOCK)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(m) if m.is_file() => {
            let value: Value = ai::read_json(agents, LOCK)?;
            if !value["skills"].is_object()
                || value.get("version").is_some_and(|v| v.as_u64() != Some(3))
            {
                return Err("无法识别 .skill-lock.json 格式，未修改安装记录".into());
            }
            Ok(Some(value))
        }
        _ => Err("安装记录不可读或指向了链接，请检查 .agents/.skill-lock.json".into()),
    }
}

fn install_record(lock: &mut Value, pkg: &Package, now: &str) -> Result<(), String> {
    let entries = lock["skills"].as_object_mut().ok_or("安装记录格式无效")?;
    let old = entries
        .iter()
        .find(|(k, _)| k.to_lowercase() == pkg.name.to_lowercase());
    let conflict = || {
        format!(
            "{} 存在不同来源的安装记录，请先检查 .agents/.skill-lock.json",
            pkg.name
        )
    };
    let Some(source) = &pkg.source else {
        // A local import has no remote revision. Never associate it with a stale GitHub lock.
        return if old.is_some() {
            Err(conflict())
        } else {
            Ok(())
        };
    };
    let path = if source.folder.is_empty() {
        "SKILL.md".to_owned()
    } else {
        format!("{}/SKILL.md", source.folder)
    };
    if let Some((key, old)) = old {
        if key != &pkg.name
            || old["sourceType"] != "github"
            || old["source"] != source.repo
            || old["skillPath"] != path
        {
            return Err(conflict());
        }
    }
    let mut entry = json!({
        "source": source.repo, "sourceType":"github",
        "sourceUrl":format!("https://github.com/{}",source.repo),
        "skillPath":path, "skillFolderHash":source.tree, "commit":source.commit,
        "installedAt":now,"updatedAt":now,
    });
    if let Some(branch) = &source.branch {
        entry["ref"] = branch.as_str().into();
    }
    entries.insert(pkg.name.clone(), entry);
    Ok(())
}

fn sync(target: &Path, link: &Path) -> Result<(), String> {
    vacant(link)?;
    #[cfg(windows)]
    let result = {
        // Stage on the destination volume, including custom folders on a different drive.
        let dir = tempfile::Builder::new()
            .prefix(".skills-manager-tmp-")
            .tempdir_in(link.parent().unwrap())
            .map_err(|e| e.to_string())?;
        let temp = dir.path().join(".junction");
        junction::create(target, &temp).and_then(|_| fs::rename(&temp, link))
    };
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    result.map_err(|e| format!("无法同步到 {}，可取消勾选后重试：{e}", link.display()))
}

#[cfg(test)]
pub(super) fn install(
    home: &Path,
    data: &Path,
    packages: &[Package],
    agents: &[String],
) -> Result<Vec<String>, String> {
    install_to(home, data, packages, &targets::test_roots(home, agents)?)
}

pub(super) fn install_to(
    home: &Path,
    data: &Path,
    packages: &[Package],
    roots: &[PathBuf],
) -> Result<Vec<String>, String> {
    let home = dunce::canonicalize(home).map_err(|e| format!("无法定位用户目录：{e}"))?;
    let base = home.join(".agents");
    let shared = base.join("skills");
    let temp = shared.join(".skills-manager-tmp");
    for dir in [&base, &shared, &temp] {
        ensure_directory(dir)?;
    }
    let stage_dir = tempfile::Builder::new()
        .prefix("install-")
        .tempdir_in(&temp)
        .map_err(|e| format!("无法创建暂存目录：{e}"))?;
    let mut names = HashSet::new();
    for pkg in packages {
        validate_name(&pkg.name)?;
        if !names.insert(pkg.name.to_lowercase()) {
            return Err("本次安装存在同名技能".into());
        }
        vacant(&shared.join(&pkg.name))?;
        stage(pkg, &stage_dir.path().join(&pkg.name))?;
    }
    // No network or file downloads inside the cross-process lock.
    let _guard = ai::lock_file(data, "skill-lock.lock")?;
    for root in roots {
        targets::check_root(root)?;
    }
    let original = read_lock(&base)?;
    let mut lock = original
        .clone()
        .unwrap_or_else(|| json!({"version":3,"skills":{}}));
    let now = format_utc_timestamp();
    for pkg in packages {
        install_record(&mut lock, pkg, &now)?;
        // NTFS does not retain Git's executable bit. Keep the Git tree for
        // upstream checks and the staged tree for local edit detection.
        #[cfg(windows)]
        if let Some(source) = &pkg.source {
            if pkg.files.iter().any(|file| file.executable) {
                let folder = stage_dir.path().join(&pkg.name);
                if let Ok(local) = crate::repository_search::updates::protection::tree_id(&folder) {
                    lock["skills"][&pkg.name]["skillsManagerLocalTree"] =
                        json!({ "upstream": source.tree, "local": local });
                }
            }
        }
        for root in roots {
            vacant(&root.join(&pkg.name))?;
        }
    }
    publish(&shared, stage_dir.path(), roots, packages, || {
        if read_lock(&base)? != original {
            return Err("安装记录在写入期间发生变化，请重试".into());
        }
        if packages.iter().any(|p| p.source.is_some()) {
            ai::write_json(&base, LOCK, &lock)?;
        }
        Ok(())
    })?;
    Ok(packages.iter().map(|p| p.name.clone()).collect())
}

pub(super) fn publish(
    shared: &Path,
    stage_dir: &Path,
    roots: &[PathBuf],
    packages: &[Package],
    commit: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let mut created = Vec::new();
    let mut links = Vec::new();
    let apply = || -> Result<(), String> {
        for pkg in packages {
            let path = shared.join(&pkg.name);
            let from = stage_dir.join(&pkg.name);
            vacant(&path)?;
            fs::rename(&from, &path).map_err(|e| format!("无法安装 {}：{e}", pkg.name))?;
            created.push((path.clone(), from));
            for root in roots {
                targets::check_root(root)?;
                let link = root.join(&pkg.name);
                sync(&path, &link)?;
                links.push((link, path.clone()));
            }
        }
        commit()
    };
    if let Err(error) = apply() {
        let mut failures = Vec::new();
        for (link, path) in links.iter().rev() {
            if let Err(e) = delete::remove_link_only(link, path) {
                failures.push(e);
            }
        }
        for (path, from) in created.iter().rev() {
            if let Err(e) = fs::rename(path, from) {
                failures.push(format!("{}：{e}", path.display()));
            }
        }
        if !failures.is_empty() {
            return Err(format!(
                "{error}。部分文件无法回退，请检查：{}",
                failures.join("，")
            ));
        }
        return Err(error);
    }
    Ok(())
}
