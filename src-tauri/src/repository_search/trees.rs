use super::lookup::{self, SearchError};
use crate::repository;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

const MAX_TREE_BYTES: usize = 8 * 1024 * 1024;

// Git object IDs only identify matching file contents for repository discovery.
// They never authorize installation or updates.
fn blob_id(text: &str) -> String {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", text.len()));
    hash.update(text.as_bytes());
    format!("{:x}", hash.finalize())
}

pub(super) fn blob_ids(text: &str) -> Vec<String> {
    let mut ids = vec![blob_id(text)];
    // Git checkouts may translate newlines. Preserve every other byte, including
    // the front matter and final newline, when comparing against repository files.
    if text.contains('\n') {
        let lf = text.replace("\r\n", "\n");
        if lf != text {
            ids.push(blob_id(&lf));
        }
        let crlf = lf.replace('\n', "\r\n");
        if crlf != text {
            ids.push(blob_id(&crlf));
        }
    }
    ids
}

#[derive(Deserialize)]
struct Tree {
    truncated: bool,
    tree: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    mode: String,
    sha: String,
}

// The empty key denotes a repository-root SKILL.md. A conflicting pair of
// same-name skills is stored as None so traversal order never selects a winner.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct SkillTree(BTreeMap<String, Option<String>>);

impl SkillTree {
    fn insert(&mut self, path: &str, sha: String) {
        let name = if path == "SKILL.md" {
            ""
        } else {
            let Some(folder) = path.strip_suffix("/SKILL.md") else {
                return;
            };
            let name = match folder.rsplit_once('/') {
                None => folder,
                Some((
                    "skills" | ".agents/skills" | ".claude/skills" | ".codex/skills"
                    | "skills/.curated" | "skills/.system",
                    name,
                )) => name,
                _ => return,
            };
            if matches!(name, "" | "." | "..") {
                return;
            }
            name
        };
        self.0
            .entry(name.to_owned())
            .and_modify(|previous| {
                if previous.as_ref() != Some(&sha) {
                    *previous = None;
                }
            })
            .or_insert(Some(sha));
    }

    fn from_tree(tree: Tree) -> Option<Self> {
        if tree.truncated {
            return None;
        }
        let mut index = Self::default();
        for entry in tree.tree {
            if entry.kind == "blob"
                && matches!(entry.mode.as_str(), "100644" | "100755")
                && entry.sha.len() == 40
                && entry.sha.bytes().all(|b| b.is_ascii_hexdigit())
            {
                index.insert(&entry.path, entry.sha.to_ascii_lowercase());
            }
        }
        Some(index)
    }

    pub(super) fn matches(&self, name: &str, blobs: &[String]) -> bool {
        self.0
            .get(name)
            .or_else(|| self.0.get(""))
            .and_then(Option::as_ref)
            .is_some_and(|id| blobs.contains(id))
    }

    #[cfg(test)]
    pub(super) fn from_paths(paths: &[(&str, &str)]) -> Self {
        let mut index = Self::default();
        for &(path, text) in paths {
            index.insert(path, blob_id(text));
        }
        index
    }
}

pub(super) async fn fetch(client: &Client, repo: &str) -> Result<Option<SkillTree>, SearchError> {
    let canonical = format!("https://github.com/{repo}");
    if repository::github_url(&canonical).as_ref() != Some(&canonical) {
        return Ok(None);
    }
    let response = client
        .get(format!(
            "https://api.github.com/repos/{repo}/git/trees/HEAD?recursive=1"
        ))
        .send()
        .await?;
    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::CONFLICT
    ) {
        return Ok(None);
    }
    let mut response = lookup::checked(response)?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_TREE_BYTES as u64)
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_TREE_BYTES {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    let tree = serde_json::from_slice(&bytes).map_err(|_| SearchError::Network)?;
    Ok(SkillTree::from_tree(tree))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_blob_ids_use_byte_length_and_preserve_final_newlines() {
        // git hash-object --stdin, UTF-8.
        let ids = blob_ids("你好\r\n");
        assert_eq!(ids[0], "0b93abe9d51b247830204c4c3c0b39fbf0b8025f");
        assert_eq!(ids[1], "e6076a05b53658ebd812398523da7f38fc552aa1");
        assert_eq!(blob_ids("你好\n")[1], ids[0]);
        assert!(!ids.contains(&blob_id("你好")));
    }

    #[test]
    fn batch_matching_checks_names_paths_and_full_contents() {
        let index = SkillTree::from_paths(&[
            ("skills/photo/SKILL.md", "one\n"),
            (".agents/skills/video/SKILL.md", "two"),
            ("skills/.curated/tool/SKILL.md", "three"),
            ("simple/SKILL.md", "four"),
            ("docs/sample/photo/SKILL.md", "unrelated"),
        ]);
        assert!(index.matches("photo", &blob_ids("one\r\n")));
        assert!(index.matches("video", &blob_ids("two")));
        assert!(index.matches("tool", &blob_ids("three")));
        assert!(index.matches("simple", &blob_ids("four")));
        assert!(!index.matches("other", &blob_ids("one\n")));
        assert!(!index.matches("photo", &blob_ids("one")));
        assert!(!index.matches("photo", &blob_ids("unrelated")));
    }

    #[test]
    fn conflicting_paths_do_not_select_a_winner() {
        let index = SkillTree::from_paths(&[
            ("SKILL.md", "root"),
            ("skills/demo/SKILL.md", "one"),
            ("demo/SKILL.md", "two"),
            (".agents/skills/demo/SKILL.md", "one"),
        ]);
        assert!(index.matches("root", &blob_ids("root")));
        for text in ["one", "two", "root"] {
            assert!(!index.matches("demo", &blob_ids(text)));
        }
    }

    #[test]
    fn truncated_trees_symlinks_and_submodules_are_not_evidence() {
        let tree = |truncated| Tree {
            truncated,
            tree: [
                ("ordinary", "blob", "100644"),
                ("symlink", "blob", "120000"),
                ("module", "commit", "160000"),
            ]
            .into_iter()
            .map(|(name, kind, mode)| Entry {
                path: format!("skills/{name}/SKILL.md"),
                kind: kind.into(),
                mode: mode.into(),
                sha: blob_id("text"),
            })
            .collect(),
        };
        assert!(SkillTree::from_tree(tree(true)).is_none());
        let index = SkillTree::from_tree(tree(false)).unwrap();
        let ids = blob_ids("text");
        assert!(index.matches("ordinary", &ids));
        assert!(!index.matches("symlink", &ids));
        assert!(!index.matches("module", &ids));
    }
}
