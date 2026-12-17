//! Untrusted attribution and migration hints. The caller must still verify the skill.

use crate::repository;
use serde_yaml::Value;

fn canonical(raw: &str) -> Option<String> {
    let raw = raw.trim();
    // Some maintainers append "(commit abc1234, YYYY-MM-DD)" to the source URL.
    let raw = raw.split_once(" (commit ").map_or(raw, |(url, _)| url);
    let path = raw.strip_prefix("https://github.com/").unwrap_or(raw);
    let (owner, _) = path.split_once('/')?;
    if !owner
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        || path.contains(['\\', '?', '#', '%'])
        || path.contains(char::is_whitespace)
        || path.split('/').any(|part| matches!(part, "." | ".."))
        || (raw == path && path.matches('/').count() != 1)
    {
        return None;
    }
    repository::github_url(&format!("https://github.com/{path}"))
}

fn unique(mut urls: impl Iterator<Item = String>) -> Option<String> {
    let first = urls.next()?;
    urls.all(|url| first.eq_ignore_ascii_case(&url))
        .then_some(first)
}

pub(super) fn declared_source(text: &str) -> Option<String> {
    let normalized = super::normalized(text);
    let front = normalized.strip_prefix("---\n")?;
    let mut end = 0;
    for line in front.split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            let fields = serde_yaml::from_str::<Value>(&front[..end]).ok()?;
            let metadata = fields.get("metadata");
            let sections = [
                Some(&fields),
                metadata,
                metadata.and_then(|m| m.get("openclaw")),
            ];
            return unique(sections.into_iter().flatten().flat_map(|section| {
                ["source", "source_repo"]
                    .into_iter()
                    .filter_map(move |key| {
                        let field = section.get(key)?;
                        canonical(field.as_str().or_else(|| field.get("url")?.as_str())?)
                    })
            }));
        }
        end += line.len();
    }
    None
}

/// Only follow explicit, same-owner moves. A README can link to arbitrary related
/// projects, examples or dependencies without changing the home of its skills.
pub(super) fn moved_repository(current: &str, readme: &str) -> Option<String> {
    let current = canonical(current)?.to_ascii_lowercase();
    let owner = current
        .strip_prefix("https://github.com/")?
        .split_once('/')?
        .0;
    let mut fenced = false;
    unique(readme.lines().filter_map(|line| {
        let line = line.trim().to_ascii_lowercase();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            return None;
        }
        if fenced {
            return None;
        }
        let line = line.trim_start_matches(['#', '>', ' ']);
        let line = line
            .strip_prefix(owner)
            .and_then(|s| s.strip_prefix("’s ").or_else(|| s.strip_prefix("'s ")))
            .unwrap_or(line);
        let dest = [
            "skills live in ",
            "skills now live in ",
            "skills have moved to ",
            "skills moved to ",
            "this repository has moved to ",
            "this repo has moved to ",
        ]
        .into_iter()
        .find_map(|prefix| line.strip_prefix(prefix))?;
        let target = if dest.starts_with('[') {
            dest.split_once("](")?.1.split_once(')')?.0
        } else {
            dest.split_whitespace().next()?.trim_end_matches('.')
        };
        let url = canonical(target)?;
        let (new_owner, _) = url.strip_prefix("https://github.com/")?.split_once('/')?;
        (owner == new_owner && url != current).then_some(url)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_source_declarations_in_redistributed_skills() {
        for front in [
            "metadata:\n  source: https://github.com/ibelick/skills (commit aa3806d, 2026-12-04)",
            "metadata:\n  source: https://github.com/ibelick/skills/tree/aa3806d/skills/create-canvas",
            "source: https://github.com/ibelick/skills/tree/main/skills/tool\nsource_repo: ibelick/skills",
            "source_repo: ibelick/skills",
            "metadata:\n  source:\n    url: https://github.com/ibelick/skills.git",
        ] {
            let text = format!("\u{feff}---\r\n{front}\r\n---\r\nExample");
            assert_eq!(declared_source(&text).as_deref(), Some("https://github.com/ibelick/skills"));
        }
    }

    #[test]
    fn ignores_ambiguous_sources_author_names_and_body_examples() {
        for front in [
            "author: ibelick\nmetadata:\n  author: owner/name",
            "source_repo: a/b\nmetadata:\n  source: https://github.com/a/c",
            "source: https://github.com.example.com/org/project",
            "source: https://github.com/org/project/../../other/path",
            "source: https://github.com/org/project/issues/1",
            "source: https://github.com@other.example/org/project",
        ] {
            let text = format!("---\n{front}\n---\nsource: https://github.com/org/project");
            assert_eq!(declared_source(&text), None);
        }
    }

    #[test]
    fn requires_an_explicit_unambiguous_same_owner_move() {
        let old = "https://github.com/ibelick/ui-skills";
        let declaration =
            "Ibelick’s skills live in [ibelick/skills](https://github.com/ibelick/skills).";
        assert_eq!(
            moved_repository(old, declaration).as_deref(),
            Some("https://github.com/ibelick/skills")
        );
        for readme in [
            "Browse [more skills](https://github.com/ibelick/skills)",
            "Skills live in [ibelick/skills](https://github.com/other/skills).",
            "Skills have moved to https://github.com/ibelick/ui-skills",
            "Skills live in ibelick/first\nSkills moved to ibelick/second",
            "```\nSkills live in ibelick/example\n```",
        ] {
            assert_eq!(moved_repository("ibelick/ui-skills", readme), None);
        }
    }
}
