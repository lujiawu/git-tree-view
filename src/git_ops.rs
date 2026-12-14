use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::fs_ops::resolve;
use crate::{AppError, ApiResult};

const MAX_PATCH_BYTES: usize = 1024 * 1024;
const MAX_DIFF_ENTRIES: usize = 5000;
const GIT_TIMEOUT_SECS: u64 = 15;

/// 所有 git 调用统一限时不写索引锁：卡住不会占满 blocking 线程，也不改动仓库。
pub fn git_command() -> Command {
    let mut command = Command::new("timeout");
    command
        .arg(GIT_TIMEOUT_SECS.to_string())
        .arg("git")
        .arg("--no-optional-locks");
    command
}

#[derive(Serialize)]
pub struct DiffEntry {
    pub status: String,
    pub path: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DiffResp {
    Dir {
        repo: String,
        path: String,
        entries: Vec<DiffEntry>,
        truncated: bool,
    },
    File {
        repo: String,
        path: String,
        untracked: bool,
        staged_patch: String,
        unstaged_patch: String,
        truncated: bool,
    },
}

pub fn find_repo(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path);
    while let Some(dir) = current {
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

fn git(repo: &Path, args: &[&str]) -> ApiResult<Vec<u8>> {
    let output = git_command()
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|err| AppError::internal(format!("启动 git 失败: {err}")))?;
    if output.status.code() == Some(124) {
        return Err(AppError::internal("git 命令超时"));
    }
    if !output.status.success() {
        return Err(AppError::bad_request(format!(
            "git 命令失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(output.stdout)
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn patch(bytes: &[u8]) -> (String, bool) {
    let truncated = bytes.len() > MAX_PATCH_BYTES;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_PATCH_BYTES)]).into_owned();
    (text, truncated)
}

/// 目录返回变更列表；文件返回该文件已暂存/未暂存的 patch。
pub fn diff(root: &Path, input: Option<&str>) -> ApiResult<DiffResp> {
    let path = resolve(root, input)?;
    let repo = find_repo(&path)
        .ok_or_else(|| AppError::bad_request("当前路径不在 git 仓库中"))?;
    let rel = path.strip_prefix(&repo).unwrap_or(Path::new(""));
    let rel_arg = if rel.as_os_str().is_empty() { ".".to_string() } else { display(rel) };
    let status = git(&repo, &["status", "--porcelain=v1", "-z", "--", &rel_arg])?;

    if path.is_file() {
        let untracked = status.starts_with(b"??");
        let (staged_patch, staged_truncated) =
            patch(&git(&repo, &["diff", "--no-color", "--cached", "--", &rel_arg])?);
        let (unstaged_patch, unstaged_truncated) =
            patch(&git(&repo, &["diff", "--no-color", "--", &rel_arg])?);
        return Ok(DiffResp::File {
            repo: display(&repo),
            path: display(&path),
            untracked,
            staged_patch,
            unstaged_patch,
            truncated: staged_truncated || unstaged_truncated,
        });
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    let mut tokens = status
        .split(|byte| *byte == 0)
        .filter(|token| !token.is_empty())
        .map(|token| String::from_utf8_lossy(token).into_owned());
    while let Some(record) = tokens.next() {
        if record.len() < 4 {
            continue;
        }
        let code = &record[..2];
        let name = &record[3..];
        // porcelain -z 的 rename/copy 记录后面紧跟一个旧路径 token。
        if code.contains('R') || code.contains('C') {
            let _old = tokens.next();
        }
        entries.push(DiffEntry { status: code.to_string(), path: display(&repo.join(name)) });
        if entries.len() >= MAX_DIFF_ENTRIES {
            truncated = true;
            break;
        }
    }

    Ok(DiffResp::Dir {
        repo: display(&repo),
        path: display(&path),
        entries,
        truncated,
    })
}
