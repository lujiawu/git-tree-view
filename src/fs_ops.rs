use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Serialize;

use crate::{AppError, ApiResult};

const MAX_TREE_ENTRIES: usize = 5000;
const MAX_SEARCH_LIMIT: usize = 500;
const DEFAULT_SEARCH_LIMIT: usize = 100;
const MAX_WALK_ENTRIES: usize = 20_000;
const MAX_WALK_DEPTH: usize = 8;
const MAX_FILE_BYTES: u64 = 512 * 1024;

#[derive(Serialize)]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_repo: bool,
}

#[derive(Serialize)]
pub struct TreeResp {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<TreeEntry>,
    pub truncated: bool,
}

#[derive(Serialize)]
pub struct SearchItem {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Serialize)]
pub struct SearchResp {
    pub path: String,
    pub query: String,
    pub limit: usize,
    pub total: usize,
    pub truncated: bool,
    pub results: Vec<SearchItem>,
}

#[derive(Serialize)]
pub struct FileResp {
    pub path: String,
    pub size: u64,
    pub truncated: bool,
    pub binary: bool,
    pub content: String,
}

/// realpath 后必须仍在 root 内，越界即拒绝。
pub fn resolve(root: &Path, input: Option<&str>) -> ApiResult<PathBuf> {
    let raw = input.unwrap_or("").trim();
    let candidate = if raw.is_empty() {
        root.to_path_buf()
    } else {
        let path = Path::new(raw);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        }
    };
    let real = candidate.canonicalize().map_err(|err| {
        AppError::not_found(format!("路径不存在或无法访问 {raw}: {err}"))
    })?;
    if real.starts_with(root) {
        Ok(real)
    } else {
        Err(AppError::forbidden("路径超出 root 边界"))
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn tree(root: &Path, input: Option<&str>) -> ApiResult<TreeResp> {
    let dir = resolve(root, input)?;
    if !dir.is_dir() {
        return Err(AppError::bad_request("path 不是目录"));
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    for item in fs::read_dir(&dir)
        .map_err(|err| AppError::internal(format!("读取目录失败: {err}")))?
        .flatten()
    {
        let name = item.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let real = match item.path().canonicalize() {
            Ok(path) if path.starts_with(root) => path,
            _ => continue,
        };
        let meta = match real.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let is_dir = meta.is_dir();
        entries.push(TreeEntry {
            name,
            path: display(&real),
            is_dir,
            is_repo: is_dir && real.join(".git").exists(),
        });
        if entries.len() >= MAX_TREE_ENTRIES {
            truncated = true;
            break;
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let parent = dir.parent().filter(|p| p.starts_with(root)).map(display);
    Ok(TreeResp { path: display(&dir), parent, entries, truncated })
}

fn is_match(text: &str, needle: &str) -> bool {
    text.to_lowercase().contains(needle)
}

fn item_from_path(path: &Path, is_dir: bool) -> SearchItem {
    SearchItem {
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        path: display(path),
        is_dir,
    }
}

/// 仓库内用 git ls-files（含未跟踪、按 gitignore 过滤）；否则受限递归。
pub fn search(
    root: &Path,
    input: Option<&str>,
    query: Option<&str>,
    limit: Option<usize>,
) -> ApiResult<SearchResp> {
    let dir = resolve(root, input)?;
    if !dir.is_dir() {
        return Err(AppError::bad_request("path 不是目录"));
    }
    let needle = query.unwrap_or("").trim().to_lowercase();
    let limit = limit.unwrap_or(DEFAULT_SEARCH_LIMIT).clamp(1, MAX_SEARCH_LIMIT);
    if needle.is_empty() {
        return Ok(SearchResp {
            path: display(&dir),
            query: needle,
            limit,
            total: 0,
            truncated: false,
            results: Vec::new(),
        });
    }
    let mut results = Vec::new();
    let mut truncated = false;

    if let Some(repo) = crate::git_ops::find_repo(&dir) {
        let rel = dir.strip_prefix(&repo).unwrap_or(Path::new(""));
        let rel_arg = if rel.as_os_str().is_empty() { ".".to_string() } else { display(rel) };
        let mut child = crate::git_ops::git_command()
            .arg("-C")
            .arg(&repo)
            .args(["ls-files", "--cached", "--others", "--exclude-standard", "-z", "--"])
            .arg(rel_arg)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| AppError::internal(format!("启动 git 失败: {err}")))?;
        let read = (|| -> ApiResult<()> {
            let stdout = match child.stdout.take() {
                Some(stdout) => stdout,
                None => return Ok(()),
            };
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                line.clear();
                let n = reader
                    .read_until(0, &mut line)
                    .map_err(|err| AppError::internal(format!("读取 git 输出失败: {err}")))?;
                if n == 0 {
                    break;
                }
                let name = String::from_utf8_lossy(&line).trim_end_matches('\0').to_string();
                if is_match(&name, &needle) {
                    results.push(item_from_path(&repo.join(&name), false));
                    if results.len() >= limit {
                        truncated = true;
                        break;
                    }
                }
            }
            Ok(())
        })();
        let _ = child.kill();
        let _ = child.wait();
        read?;
    } else {
        // 广度优先：先扫浅层，避免预算被某个深层缓存目录吃光。
        let mut queue = VecDeque::from([(dir.clone(), 0usize)]);
        let mut scanned = 0usize;
        while let Some((folder, depth)) = queue.pop_front() {
            let entries = match fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for item in entries.flatten() {
                scanned += 1;
                let name = item.file_name().to_string_lossy().into_owned();
                if name == ".git" || item.file_type().map(|t| t.is_symlink()).unwrap_or(true) {
                    continue;
                }
                let path = item.path();
                let is_dir = path.is_dir();
                if is_match(&display(&path), &needle) {
                    results.push(item_from_path(&path, is_dir));
                    if results.len() >= limit {
                        truncated = true;
                        break;
                    }
                }
                if is_dir && depth < MAX_WALK_DEPTH {
                    queue.push_back((path, depth + 1));
                }
                if scanned >= MAX_WALK_ENTRIES {
                    truncated = true;
                    break;
                }
            }
            if truncated {
                break;
            }
        }
    }

    results.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(SearchResp {
        path: display(&dir),
        query: needle,
        limit,
        total: results.len(),
        truncated,
        results,
    })
}

pub fn file(root: &Path, input: Option<&str>) -> ApiResult<FileResp> {
    let path = resolve(root, input)?;
    if !path.is_file() {
        return Err(AppError::bad_request("path 不是文件"));
    }
    let size = path.metadata().map_err(|err| AppError::internal(err.to_string()))?.len();
    let reader = File::open(&path)
        .map_err(|err| AppError::internal(format!("打开文件失败: {err}")))?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|err| AppError::internal(format!("读取文件失败: {err}")))?;
    let binary = bytes.iter().take(8192).any(|&byte| byte == 0);
    let content = if binary { String::new() } else { String::from_utf8_lossy(&bytes).into_owned() };
    Ok(FileResp {
        path: display(&path),
        size,
        truncated: size > MAX_FILE_BYTES,
        binary,
        content,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use std::process::Command;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gtv-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join(".gitignore"), b"ignored.txt\n").unwrap();
        fs::write(dir.join("sub/keep.txt"), b"keep").unwrap();
        fs::write(dir.join("sub/ignored.txt"), b"ignored").unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn resolve_rejects_paths_outside_root() {
        let root = fixture();
        assert!(resolve(&root, Some("/etc")).is_err());
        assert!(resolve(&root, Some(&format!("{}/sub", root.display()))).is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn search_honors_gitignore_in_a_repo() {
        let root = fixture();
        Command::new("git").arg("-C").arg(&root).args(["init", "-q"]).status().unwrap();
        let resp = search(&root, None, Some("txt"), None).unwrap();
        let names: Vec<_> = resp.results.iter().map(|item| item.name.as_str()).collect();
        assert!(names.contains(&"keep.txt"));
        assert!(!names.contains(&"ignored.txt"));
        fs::remove_dir_all(root).unwrap();
    }
}
