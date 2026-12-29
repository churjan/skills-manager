use super::*;
use crate::{inventory, repository};
use serde_json::{json, Value};

pub(super) fn sample(name: &str) -> Package {
    Package {
        name: name.into(),
        source: Some(Github {
            repo: "org/collection".into(),
            folder: format!("skills/{name}"),
            tree: "a".repeat(40),
            commit: "b".repeat(40),
            branch: None,
        }),
        files: vec![
            Asset {
                path: "SKILL.md".into(),
                bytes: format!("---\nname: {name}\n---\n# Test").into_bytes(),
                executable: false,
            },
            Asset {
                path: "references/data.bin".into(),
                bytes: vec![0, 10, 255],
                executable: false,
            },
        ],
    }
}

#[test]
fn local_snapshot_to_catalog_to_install_preserves_attachments_and_rejects_stale_ids() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let input = home.join("demo");
    fs::create_dir_all(input.join("assets")).unwrap();
    fs::write(input.join("SKILL.md"), "---\nname: 会议整理\n---\n# Demo").unwrap();
    fs::write(input.join("assets/notes.txt"), "example").unwrap();
    let source = Source::Local(local::discover(&input).unwrap().pop().unwrap());
    let mut catalog = Catalog::default();
    let item = catalog.candidate(home, source.clone());
    assert!(!item.installed);
    assert!(catalog
        .selection(&[item.id.clone(), item.id.clone()])
        .is_err());
    assert!(catalog.selection(&["../demo".into()]).is_err());
    let selection = catalog.selection(std::slice::from_ref(&item.id)).unwrap();
    catalog.begin();
    assert!(catalog.get(&item.id).is_err());
    let batch = tauri::async_runtime::block_on(prepare(selection)).unwrap();
    assert_eq!(
        write::install(home, home, &batch, &[]).unwrap(),
        ["会议整理"]
    );
    assert_eq!(
        fs::read_to_string(home.join(".agents/skills/会议整理/assets/notes.txt")).unwrap(),
        "example"
    );
    assert!(!home.join(".agents/.skill-lock.json").exists());
    let current = catalog.candidate(home, source);
    assert!(current.installed);
    catalog.record_installed(&inventory::scan(home).skills);
    assert!(catalog.selection(&[current.id]).is_err());
}

#[test]
fn shared_agents_use_one_copy_and_preserve_preexisting_links() {
    let dir = tempfile::tempdir().unwrap();
    let home = dunce::canonicalize(dir.path()).unwrap();
    let old = home.join(".agents/skills/old");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(home.join(".codex/skills")).unwrap();
    let old_link = home.join(".codex/skills/old");
    crate::link_test_directory(&old_link, &old);
    let agents = [
        ".cline",
        ".warp",
        ".codex",
        ".cursor",
        ".config/devin",
        ".config/opencode",
        ".claude",
    ]
    .map(String::from);
    write::install(&home, &home, &[sample("demo")], &agents).unwrap();
    let shared = home.join(".agents/skills/demo");
    assert!(shared.join("SKILL.md").is_file());
    for agent in &agents[..agents.len() - 1] {
        assert!(!home.join(agent).join("skills/demo").exists());
    }
    assert_eq!(dunce::canonicalize(old_link).unwrap(), old);
    assert_eq!(
        dunce::canonicalize(home.join(".claude/skills/demo")).unwrap(),
        shared
    );
    assert_eq!(inventory::scan(&home).skills.len(), 2);
}

#[test]
fn github_batch_installs_real_agent_links_and_preserves_unrelated_records() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let base = home.join(".agents");
    ai::write_json(
        &base,
        ".skill-lock.json",
        &json!({"version":3,"skills":{"keep":{"key":"value"}},"dismissed":{"a":1}}),
    )
    .unwrap();
    let mut pinned = sample("second");
    let repo = pinned.source.as_mut().unwrap();
    repo.folder.clear();
    repo.branch = Some("feature/next".into());
    let mut first = sample("first");
    first.files[1].executable = true;
    let batch = [first, pinned];
    let folders = [
        ".claude",
        ".gemini/config",
        ".openclaw",
        ".codebuddy",
        ".continue",
        ".trae",
    ];
    for folder in folders {
        fs::create_dir_all(home.join(folder).join("skills")).unwrap();
    }
    let mut agents = folders.map(String::from).to_vec();
    agents.push(".openclaw".into());
    assert_eq!(
        write::install(home, home, &batch, &agents).unwrap(),
        ["first", "second"]
    );
    let lock: Value = ai::read_json(&base, ".skill-lock.json").unwrap();
    assert_eq!(lock["skills"]["keep"]["key"], "value");
    assert_eq!(lock["dismissed"]["a"], 1);
    let first = &lock["skills"]["first"];
    #[cfg(windows)]
    {
        let tree =
            crate::repository_search::updates::protection::tree_id(&base.join("skills/first"))
                .unwrap();
        assert_eq!(first["skillsManagerLocalTree"]["local"], tree);
        assert_eq!(
            first["skillsManagerLocalTree"]["upstream"],
            first["skillFolderHash"]
        );
    }
    assert_eq!(first["skillPath"], "skills/first/SKILL.md");
    assert_eq!(first["commit"], "b".repeat(40));
    assert!(repository::install_time(first).is_some());
    assert_eq!(lock["skills"]["second"]["ref"], "feature/next");
    assert_eq!(lock["skills"]["second"]["skillPath"], "SKILL.md");
    let tracked = repository::installed(home);
    assert!(tracked["second"].tracked.is_none());
    assert_eq!(
        tracked["first"].tracked.as_ref().unwrap().hash,
        "a".repeat(40)
    );
    let report = inventory::scan(home);
    let copies: Vec<_> = report.skills.iter().filter(|s| s.name == "first").collect();
    assert_eq!(copies.len(), folders.len() + 1);
    assert_eq!(copies.iter().filter(|s| s.linked).count(), folders.len());
    for folder in folders {
        for name in ["first", "second"] {
            let link = home.join(folder).join("skills").join(name);
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(
                dunce::canonicalize(link).unwrap(),
                dunce::canonicalize(base.join("skills").join(name)).unwrap()
            );
        }
    }
    for s in copies {
        assert_eq!(s.lock_name.as_deref(), Some("first"));
        assert_eq!(
            s.repository.as_deref(),
            Some("https://github.com/org/collection")
        );
        assert_eq!(
            fs::read(s.directory.join("references/data.bin")).unwrap(),
            [0, 10, 255]
        );
    }
}

#[test]
fn rejects_existing_destinations_and_damaged_or_unrelated_records() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let target = home.join(".claude/skills/second");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), "important").unwrap();
    let batch = [sample("first"), sample("second")];
    assert!(write::install(home, home, &batch, &[".claude".into()]).is_err());
    assert_eq!(
        fs::read_to_string(target.join("keep")).unwrap(),
        "important"
    );
    assert!(!home.join(".agents/skills/first").exists());
    let lock = home.join(".agents/.skill-lock.json");
    for data in [
        "broken",
        r#"{"version":3,"skills":{"first":{"source":"another/repo"}}}"#,
    ] {
        fs::write(&lock, data).unwrap();
        assert!(write::install(home, home, &batch, &[]).is_err());
        assert_eq!(fs::read_to_string(&lock).unwrap(), data);
        assert!(!home.join(".agents/skills/first").exists());
    }
}

#[test]
fn late_failure_returns_every_folder_to_staging_and_removes_only_new_links() {
    let dir = tempfile::tempdir().unwrap();
    let home = dunce::canonicalize(dir.path()).unwrap();
    let stage = home.join("stage");
    let shared = home.join("shared");
    let roots = [
        home.join(".codex/skills"),
        home.join(".config/opencode/skills"),
    ];
    for root in &roots {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join("keep"), "original").unwrap();
    }
    fs::create_dir(&shared).unwrap();
    let batch = [sample("one"), sample("two")];
    for p in &batch {
        fs::create_dir_all(stage.join(&p.name)).unwrap();
    }
    let error = write::publish(&shared, &stage, &roots, &batch, || {
        assert!(roots.iter().all(|root| root.join("two").is_dir()));
        Err("模拟安装记录写入失败".into())
    })
    .unwrap_err();
    assert_eq!(error, "模拟安装记录写入失败");
    for root in &roots {
        assert_eq!(fs::read_to_string(root.join("keep")).unwrap(), "original");
    }
    for p in &batch {
        assert!(stage.join(&p.name).exists());
        for root in &roots {
            assert!(fs::symlink_metadata(root.join(&p.name)).is_err());
        }
        assert!(!shared.join(&p.name).exists());
    }
}

#[test]
fn unknown_sync_keys_and_path_traversal_cannot_write_to_existing_directories() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let outside = dir.path().join("outside");
    fs::create_dir_all(home.join(".claude/skills")).unwrap();
    fs::create_dir_all(home.join(".config")).unwrap();
    fs::create_dir_all(home.join("unknown/skills")).unwrap();
    fs::create_dir_all(outside.join("skills")).unwrap();
    for bad in [
        "",
        "agents",
        "claude",
        "unknown",
        "../outside",
        r"..\outside",
        ".config/../../outside",
        ".config/../.claude",
        outside.to_str().unwrap(),
    ] {
        let keys = [".claude".into(), bad.into()];
        assert!(
            write::install(&home, &home, &[sample("demo")], &keys).is_err(),
            "{bad}"
        );
        assert!(!home.join(".agents/skills/demo").exists());
        assert!(!home.join(".agents/.skill-lock.json").exists());
        for root in [
            home.join(".claude/skills"),
            home.join("unknown/skills"),
            outside.join("skills"),
        ] {
            assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        }
    }
}

#[test]
fn missing_enabled_targets_are_created_only_when_selected() {
    for (key, existing, missing) in [
        (".trae", "", ".trae"),
        (".codebuddy", ".codebuddy", ".codebuddy/skills"),
        (".snowflake/cortex", ".snowflake", ".snowflake/cortex"),
        (
            ".snowflake/cortex",
            ".snowflake/cortex",
            ".snowflake/cortex/skills",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::create_dir_all(home.join(existing)).unwrap();
        fs::create_dir_all(home.join(".continue/skills")).unwrap();
        let keys = [".continue".into(), key.into()];
        write::install(home, home, &[sample("demo")], &keys).unwrap();
        assert!(home.join(missing).is_dir());
        assert!(home.join(key).join("skills/demo/SKILL.md").is_file());
        assert!(home.join(".continue/skills/demo/SKILL.md").is_file());
        assert!(!home.join(".claude").exists());
    }
}

#[test]
fn dedicated_target_rejects_redirected_parents_and_skill_roots() {
    for level in [
        ".snowflake",
        ".snowflake/cortex",
        ".snowflake/cortex/skills",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let elsewhere = dir.path().join("outside");
        let link = home.join(level);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::create_dir_all(home.join(".continue/skills")).unwrap();
        let redirected = elsewhere.join(
            Path::new(".snowflake/cortex/skills")
                .strip_prefix(level)
                .unwrap(),
        );
        fs::create_dir_all(&redirected).unwrap();
        crate::link_test_directory(&link, &elsewhere);
        let keys = [".continue".into(), ".snowflake/cortex".into()];
        assert!(write::install(&home, &home, &[sample("demo")], &keys).is_err());
        assert_eq!(fs::read_dir(&redirected).unwrap().count(), 0);
        assert!(!home.join(".agents/skills/demo").exists());
        assert!(!home.join(".agents/.skill-lock.json").exists());
        assert!(fs::symlink_metadata(home.join(".continue/skills/demo")).is_err());
    }
}

#[test]
fn existing_agent_folder_link_to_shared_library_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let shared = home.join(".agents/skills");
    let root = home.join(".snowflake/cortex/skills");
    fs::create_dir_all(&shared).unwrap();
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    crate::link_test_directory(&root, &shared);
    write::install(home, home, &[sample("demo")], &[".snowflake/cortex".into()]).unwrap();
    assert!(fs::symlink_metadata(&root).unwrap().is_symlink());
    assert!(root.join("demo/SKILL.md").is_file());
    assert!(fs::symlink_metadata(shared.join("demo")).unwrap().is_dir());
    assert!(!home.join(".codebuddy").exists());
    assert!(!home.join(".continue").exists());
}

#[test]
fn refuses_unsafe_paths_symlink_roots_and_ambiguous_destinations() {
    for path in [
        "../a",
        "./b",
        "/bad",
        "C:/bad",
        r"..\bad",
        "a//b",
        "data:stream",
        "foo/NUL.txt",
        "COM2",
        "a/.git/config",
        "aa./bb",
        "file ",
    ] {
        assert!(validate_path(path).is_err(), "{path}");
    }
    for name in [".system", "temp/dir", "node_modules", ".skills-manager-tmp"] {
        assert!(validate_name(name).is_err(), "{name}");
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut bad = sample("bad");
    bad.files[1].path = "../escape".into();
    assert!(write::install(home, home, &[bad], &[]).is_err());
    assert!(write::install(home, home, &[sample("A"), sample("a")], &[]).is_err());
    let target = home.join("elsewhere");
    fs::create_dir_all(target.join("skills")).unwrap();
    crate::link_test_directory(&home.join(".claude"), &target);
    assert!(write::install(home, home, &[sample("demo")], &[".claude".into()]).is_err());
    assert_eq!(fs::read_dir(target.join("skills")).unwrap().count(), 0);
}
