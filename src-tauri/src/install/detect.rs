use super::catalog::AGENTS;
use regex::{Captures, Regex};
use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
    sync::LazyLock,
};

// Vercel Skills' runDetect tests configuration markers. These are read-only
// hints, independent of both the destination directory and the user's switch.
pub(super) enum Probe {
    Home(&'static str),
    Cwd(&'static str),
    Config(&'static str),
    Absolute(&'static str),
    EnvHome(&'static str, &'static str),
    EnvChild(&'static str, &'static str),
    AstrBot,
    OpenClaw,
    Hermes,
    Qwen,
    Reasonix,
}

struct Context<'a> {
    home: &'a Path,
    cwd: &'a Path,
    windows: bool,
    env: &'a dyn Fn(&str) -> Option<String>,
    exists: &'a dyn Fn(&Path) -> bool,
}

impl Context<'_> {
    fn value(&self, key: &str) -> Option<String> {
        let value = (self.env)(key)?;
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    fn expand_home(&self, value: &str) -> PathBuf {
        if value == "~" {
            self.home.to_owned()
        } else if value.starts_with("~/") || value.starts_with("~\\") {
            value[2..]
                .split(['/', '\\'])
                .fold(self.home.to_owned(), |p, s| p.join(s))
        } else {
            self.cwd.join(value)
        }
    }

    fn hermes_dir(&self) -> PathBuf {
        if let Some(value) = self.value("HERMES_HOME") {
            // Hermes expands variables before ~ and leaves unset variables intact.
            static UNIX: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"\$(?:\{([^}]+)\}|([a-zA-Z0-9_]+))").unwrap());
            static WIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"%([^%]+)%").unwrap());
            let expand = |m: &Captures<'_>| {
                let key = m.get(1).or_else(|| m.get(2)).unwrap().as_str();
                (self.env)(key).unwrap_or_else(|| m[0].to_owned())
            };
            let path = UNIX.replace_all(&value, expand);
            return if self.windows {
                self.expand_home(&WIN.replace_all(&path, expand))
            } else {
                self.expand_home(&path)
            };
        }
        let suffix = (self.env)("HERMES_DATA_DIR_SUFFIX").unwrap_or_default();
        if self.windows {
            self.value("LOCALAPPDATA")
                .map(|v| self.cwd.join(v))
                .unwrap_or_else(|| self.home.join("AppData/Local"))
                .join(format!("hermes{suffix}"))
        } else {
            self.home.join(format!(".hermes{suffix}"))
        }
    }

    fn matches(&self, probe: &Probe) -> bool {
        use Probe::*;
        let exists = self.exists;
        let path = match *probe {
            Home(rel) => self.home.join(rel),
            Cwd(rel) => self.cwd.join(rel),
            Absolute(path) => self.cwd.join(path),
            Config(rel) => self
                .value("XDG_CONFIG_HOME")
                .map(|v| self.cwd.join(v))
                .unwrap_or_else(|| self.home.join(".config"))
                .join(rel),
            EnvHome(key, fallback) => self
                .value(key)
                .map(|v| self.cwd.join(v))
                .unwrap_or_else(|| self.home.join(fallback)),
            EnvChild(key, child) => {
                return self
                    .value(key)
                    .is_some_and(|v| exists(&self.cwd.join(v).join(child)))
            }
            AstrBot => {
                return self.value("ASTRBOT_ROOT").is_some()
                    || exists(&self.home.join(".astrbot"))
                    || exists(&self.cwd.join("astrbot"))
                    || exists(&self.cwd.join("data/plugins"))
            }
            OpenClaw => {
                if let Some(state) = self.value("OPENCLAW_STATE_DIR") {
                    return exists(&self.expand_home(&state));
                }
                let base = self
                    .value("OPENCLAW_HOME")
                    .filter(|v| v != "undefined" && v != "null")
                    .map(|v| self.expand_home(&v))
                    .unwrap_or_else(|| self.home.to_owned());
                return [".openclaw", ".clawdbot", ".moltbot"]
                    .iter()
                    .any(|p| exists(&base.join(p)));
            }
            Hermes => self.hermes_dir(),
            Qwen => (self.env)("QWEN_HOME")
                .filter(|s| !s.is_empty())
                .map(|s| self.expand_home(&s))
                .unwrap_or_else(|| self.home.join(".qwen")),
            Reasonix => self
                .value("REASONIX_HOME")
                .map(|v| self.cwd.join(v))
                .unwrap_or_else(|| {
                    if self.windows {
                        self.value("APPDATA")
                            .map(|v| self.cwd.join(v))
                            .unwrap_or_else(|| self.home.join("AppData/Roaming"))
                            .join("reasonix")
                    } else {
                        self.home.join(".reasonix")
                    }
                }),
        };
        exists(&path)
    }

    fn detect(&self) -> HashSet<String> {
        AGENTS
            .iter()
            .filter(|(_, probes, _, _)| probes.iter().any(|p| self.matches(p)))
            .map(|a| a.0.to_owned())
            .collect()
    }
}

pub(super) fn detect(home: &Path) -> HashSet<String> {
    let cwd = env::current_dir().unwrap_or_else(|_| home.to_owned());
    Context {
        home,
        cwd: &cwd,
        windows: cfg!(windows),
        env: &|key| env::var(key).ok(),
        exists: &Path::exists,
    }
    .detect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn continue_requires_a_home_or_project_marker_even_with_a_local_cn_command() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let cwd = tmp.path().join("app");
        let bin = cwd.join("node_modules/.bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("cn.cmd"), "@node ../cn/bin/cn.mjs").unwrap();
        let extensions = home.join(".vscode/extensions/continue.continue-1");
        fs::create_dir_all(&extensions).unwrap();
        fs::write(extensions.join("package.json"), "{}").unwrap();
        fs::create_dir_all(home.join(".agents/skills")).unwrap();
        let ctx = Context {
            home: &home,
            cwd: &cwd,
            windows: true,
            env: &|key| (key == "PATH").then(|| bin.display().to_string()),
            exists: &Path::exists,
        };
        assert!(!ctx.detect().contains(".continue"));
        assert!(!home.join(".continue").exists());
        fs::create_dir(cwd.join(".continue")).unwrap();
        assert!(ctx.detect().contains(".continue"));
        fs::remove_dir(cwd.join(".continue")).unwrap();
        assert!(!ctx.detect().contains(".continue"));
        fs::create_dir_all(home.join(".continue/skills")).unwrap();
        assert!(ctx.detect().contains(".continue"));
    }

    fn scan(windows: bool, vars: &[(&str, &str)], paths: &[&str]) -> HashSet<String> {
        Context {
            home: Path::new("user"),
            cwd: Path::new("project"),
            windows,
            env: &|key| vars.iter().find(|v| v.0 == key).map(|v| v.1.to_owned()),
            exists: &|p| paths.iter().any(|v| p == Path::new(v)),
        }
        .detect()
    }

    #[test]
    fn marker_rules_do_not_follow_skill_destinations_or_labels() {
        assert!(scan(
            false,
            &[],
            &[
                "user/.agents/skills",
                "user/.gemini/config",
                "user/.xum",
                "user/.zenflow"
            ]
        )
        .is_empty());
        let result = scan(
            false,
            &[],
            &[
                "user/.mux",
                "user/.zencoder",
                "user/.gemini/config/config.json",
                "user/.gemini/antigravity-cli",
                "user/.kilocode",
                "project/.codebuddy",
                "project/.jazz",
                "project/data/plugins",
            ],
        );
        let expected = [
            ".xum",
            ".zencoder",
            ".zenflow",
            ".gemini/config",
            ".antigravity-cli",
            ".kilo",
            ".codebuddy",
            ".jazz",
            ".astrbot",
        ];
        assert_eq!(result, expected.map(String::from).into_iter().collect());
    }

    #[test]
    fn respects_config_and_platform_overrides() {
        for windows in [true, false] {
            let result = scan(
                windows,
                &[
                    ("XDG_CONFIG_HOME", " alternate "),
                    ("CLAUDE_CONFIG_DIR", "private"),
                    ("QWEN_HOME", "~/qwen"),
                    ("ASTRBOT_ROOT", "configured"),
                    ("CODEX_HOME", "other"),
                ],
                &[
                    "user/.claude",
                    "user/.codex",
                    "user/.config/amp",
                    "project/alternate/opencode",
                    "project/alternate/devin",
                    "user/qwen",
                    "user/.config/crush",
                ],
            );
            assert_eq!(
                result,
                [
                    ".config/opencode",
                    ".config/devin",
                    ".qwen",
                    ".astrbot",
                    ".config/crush"
                ]
                .map(String::from)
                .into_iter()
                .collect()
            );
        }
        let win = scan(
            true,
            &[
                ("APPDATA", "roaming"),
                ("LOCALAPPDATA", "local"),
                ("HERMES_DATA_DIR_SUFFIX", "-dev"),
            ],
            &[
                "project/roaming/Zed",
                "project/roaming/reasonix",
                "project/local/hermes-dev",
            ],
        );
        assert_eq!(
            win,
            [".zed", ".reasonix", ".hermes"]
                .map(String::from)
                .into_iter()
                .collect()
        );
        let unix = scan(
            false,
            &[],
            &[
                "/etc/codex",
                "/Applications/ZCode.app",
                "user/.hermes",
                "user/.reasonix",
            ],
        );
        assert_eq!(
            unix,
            [".codex", ".zcode", ".hermes", ".reasonix"]
                .map(String::from)
                .into_iter()
                .collect()
        );
    }

    #[test]
    fn custom_home_precedence_and_expansion() {
        assert!(scan(
            true,
            &[
                ("HERMES_HOME", "$BASE/%PROFILE%"),
                ("BASE", "~/storage"),
                ("PROFILE", "alpha")
            ],
            &["user/storage/alpha"]
        )
        .contains(".hermes"));
        assert!(scan(
            true,
            &[("OPENCLAW_HOME", "~/other")],
            &["user/other/.clawdbot"]
        )
        .contains(".openclaw"));
        assert!(!scan(
            false,
            &[("OPENCLAW_STATE_DIR", "missing")],
            &["user/.openclaw", "user/.moltbot"]
        )
        .contains(".openclaw"));
    }
}
