use super::catalog::AGENTS;
use std::path::{Component, Path, PathBuf};

pub(super) const SHARED: &str = ".agents";

fn setting(key: &str) -> Option<PathBuf> {
    // Keep test installs inside their temporary homes.
    if cfg!(test) {
        return None;
    }
    std::env::var_os(key).map(PathBuf::from)
}

pub(super) fn builtin(home: &Path, id: &str) -> Option<PathBuf> {
    resolve_for(home, id, cfg!(windows), setting)
}

fn resolve_for(
    home: &Path,
    id: &str,
    windows: bool,
    env: impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let global = if id == SHARED {
        SHARED
    } else {
        AGENTS.iter().find(|a| a.0 == id)?.3
    };
    let absolute = |name: &str| {
        let value = env(name)?;
        let path = value
            .strip_prefix("~")
            .map(|p| home.join(p))
            .unwrap_or(value);
        (path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)))
            .then_some(path)
    };
    // Use the global destination, not the project directory or a detection hint.
    let base = match global {
        ".claude" => absolute("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(global)),
        ".openclaw" => absolute("OPENCLAW_STATE_DIR").unwrap_or_else(|| {
            let root = absolute("OPENCLAW_HOME").unwrap_or_else(|| home.to_owned());
            [".openclaw", ".clawdbot", ".moltbot"]
                .into_iter()
                .map(|dir| root.join(dir))
                .find(|p| p.exists())
                .unwrap_or_else(|| root.join(global))
        }),
        ".hermes" => absolute("HERMES_HOME").unwrap_or_else(|| {
            let suffix = env("HERMES_DATA_DIR_SUFFIX")
                .filter(|p| p.components().count() == 1 && p.file_name().is_some())
                .unwrap_or_default();
            let mut name = std::ffi::OsString::from(if windows { "hermes" } else { ".hermes" });
            name.push(suffix.file_name().unwrap_or_default());
            if windows {
                absolute("LOCALAPPDATA")
                    .unwrap_or_else(|| home.join("AppData/Local"))
                    .join(name)
            } else {
                home.join(name)
            }
        }),
        _ => home.join(global),
    };
    Some(base.join("skills"))
}

// Inventory only. Do not route new installations to these legacy locations.
// The regular inventory already reads ~/.<tool>/skills and one level below.
pub(super) fn legacy_roots(home: &Path) -> impl Iterator<Item = (PathBuf, String)> + '_ {
    [
        ".config/devin",
        ".config/opencode",
        ".config/goose",
        ".config/crush",
        ".gitlab/duo",
        ".codex",
        ".continue",
        ".kimi-code",
        ".grok",
        ".copilot",
        ".pi/agent",
        ".hermes",
        ".openclaw",
    ]
    .into_iter()
    .filter_map(|id| {
        let path = old_root(home, id, cfg!(windows), setting)?;
        (path != home.join(id).join("skills")).then(|| (path, id.to_owned()))
    })
}

fn old_root(
    home: &Path,
    id: &str,
    windows: bool,
    env: impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let absolute = |name: &str| {
        env(name).filter(|dir| {
            dir.is_absolute() && !dir.components().any(|c| matches!(c, Component::ParentDir))
        })
    };
    let roaming = || absolute("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"));
    let xdg = |sub: &str| {
        absolute("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home.join(".config"))
            .join(sub)
    };
    let base = match id {
        ".config/devin" if windows => roaming().join("devin"),
        ".config/devin" => xdg("devin"),
        ".config/opencode" => xdg("opencode"),
        ".config/goose" if windows => roaming().join("Block/goose/config"),
        ".config/crush" if windows => absolute("LOCALAPPDATA")
            .unwrap_or_else(|| home.join("AppData/Local"))
            .join("crush"),
        ".config/crush" => xdg("crush"),
        ".gitlab/duo" => absolute("GLAB_CONFIG_DIR")
            .or_else(|| absolute("XDG_CONFIG_HOME").map(|p| p.join("gitlab/duo")))
            .unwrap_or_else(|| {
                if windows {
                    roaming().join("GitLab/duo")
                } else {
                    home.join(id)
                }
            }),
        ".codex" => absolute("CODEX_HOME").unwrap_or_else(|| home.join(id)),
        ".continue" => absolute("CONTINUE_GLOBAL_DIR").unwrap_or_else(|| home.join(id)),
        ".kimi-code" => absolute("KIMI_CODE_HOME").unwrap_or_else(|| home.join(id)),
        ".grok" => absolute("GROK_HOME").unwrap_or_else(|| home.join(id)),
        ".copilot" => absolute("COPILOT_HOME").unwrap_or_else(|| home.join(id)),
        ".pi/agent" => absolute("PI_CODING_AGENT_DIR").unwrap_or_else(|| home.join(id)),
        ".hermes" => absolute("HERMES_HOME").unwrap_or_else(|| home.join(id)),
        ".openclaw" => absolute("OPENCLAW_STATE_DIR").unwrap_or_else(|| home.join(id)),
        _ => home.join(id),
    };
    Some(base.join("skills"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_paths_ignore_project_and_legacy_directories() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        for windows in [true, false] {
            for id in [
                ".codex",
                ".cursor",
                ".config/opencode",
                ".config/devin",
                ".cline",
                ".warp",
                ".antigravity-cli",
                ".gemini",
            ] {
                assert_eq!(
                    resolve_for(home, id, windows, |k| Some(home.join(k))),
                    Some(home.join(".agents/skills"))
                );
            }
            for id in [".replit", ".eve", ".promptscript", ".universal", ".unknown"] {
                assert_eq!(resolve_for(home, id, windows, |_| None), None);
            }
            for id in [
                ".gemini/config",
                ".openclaw",
                ".snowflake/cortex",
                ".claude",
                ".codebuddy",
            ] {
                assert_eq!(
                    resolve_for(home, id, windows, |_| None),
                    Some(home.join(id).join("skills"))
                );
            }
        }
        assert_eq!(
            resolve_for(home, ".hermes", true, |_| None),
            Some(home.join("AppData/Local/hermes/skills"))
        );
        assert_eq!(
            resolve_for(home, ".hermes", false, |_| None),
            Some(home.join(".hermes/skills"))
        );
        assert_eq!(
            resolve_for(home, ".claude", true, |_| Some(home.join("../other"))),
            Some(home.join(".claude/skills"))
        );
        assert_eq!(
            resolve_for(home, ".claude", true, |_| Some(home.join("other"))),
            Some(home.join("other/skills"))
        );
        std::fs::create_dir(home.join(".clawdbot")).unwrap();
        assert_eq!(
            builtin(home, ".openclaw"),
            Some(home.join(".clawdbot/skills"))
        );
        assert_eq!(
            resolve_for(home, ".openclaw", false, |key| Some(home.join(key))),
            Some(home.join("OPENCLAW_STATE_DIR/skills"))
        );
    }
}
