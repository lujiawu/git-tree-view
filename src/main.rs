use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{header, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use clap::Parser;
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};

mod fs_ops;
mod git_ops;

#[derive(Debug, Parser)]
#[command(name = "git-tree-view", about = "Minimal tree + git diff viewer")]
struct Cli {
    /// Listen port
    #[arg(long, default_value_t = 8081)]
    port: u16,

    /// Filesystem root to browse
    #[arg(long, default_value = ".")]
    root: String,
}

#[derive(RustEmbed)]
#[folder = "static"]
struct Assets;

struct AppState {
    root: PathBuf,
}

type ApiResult<T> = Result<T, AppError>;

#[derive(Debug)]
struct AppError {
    status: StatusCode,
    message: String,
}

impl AppError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into() }
    }

    fn forbidden(message: impl Into<String>) -> Self {
        Self { status: StatusCode::FORBIDDEN, message: message.into() }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: message.into() }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self { status: StatusCode::INTERNAL_SERVER_ERROR, message: message.into() }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct ErrorBody {
            error: String,
        }
        (self.status, Json(ErrorBody { error: self.message })).into_response()
    }
}

fn join_err(err: tokio::task::JoinError) -> AppError {
    AppError::internal(format!("任务执行失败: {err}"))
}

#[derive(Debug, Deserialize)]
struct PathQuery {
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    path: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn tree_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<fs_ops::TreeResp>> {
    let root = state.root.clone();
    let input = query.path;
    let result = tokio::task::spawn_blocking(move || fs_ops::tree(&root, input.as_deref()))
        .await
        .map_err(join_err)??;
    Ok(Json(result))
}

async fn search_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<fs_ops::SearchResp>> {
    let root = state.root.clone();
    let (input, needle, limit) = (query.path, query.q, query.limit);
    let result = tokio::task::spawn_blocking(move || {
        fs_ops::search(&root, input.as_deref(), needle.as_deref(), limit)
    })
    .await
    .map_err(join_err)??;
    Ok(Json(result))
}

async fn diff_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<git_ops::DiffResp>> {
    let root = state.root.clone();
    let input = query.path;
    let result = tokio::task::spawn_blocking(move || git_ops::diff(&root, input.as_deref()))
        .await
        .map_err(join_err)??;
    Ok(Json(result))
}

async fn file_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<fs_ops::FileResp>> {
    let root = state.root.clone();
    let input = query.path;
    let result = tokio::task::spawn_blocking(move || fs_ops::file(&root, input.as_deref()))
        .await
        .map_err(join_err)??;
    Ok(Json(result))
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

fn serve_index() -> Response {
    match Assets::get("index.html") {
        Some(file) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            file.data.to_vec(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "index.html missing").into_response(),
    }
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.is_empty() || path.starts_with("view") {
        return serve_index();
    }
    if path.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match Assets::get(path) {
        Some(file) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, content_type(path))],
            file.data.to_vec(),
        )
            .into_response(),
        None => serve_index(),
    }
}

fn allowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [first, second, _, _] = v4.octets();
            // Tailscale 使用 100.64.0.0/10，只有尾网节点会持有该段地址。
            v4.is_loopback() || (first == 100 && (second & 0xc0) == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

async fn allow_local_or_tailnet(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if allowed_ip(peer.ip()) {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let root = PathBuf::from(&cli.root)
        .canonicalize()
        .map_err(|err| anyhow::anyhow!("root 不存在或无法访问 {}: {err}", cli.root))?;

    let state = Arc::new(AppState { root });
    let app = Router::new()
        .route("/api/tree", get(tree_handler))
        .route("/api/search", get(search_handler))
        .route("/api/diff", get(diff_handler))
        .route("/api/file", get(file_handler))
        .fallback(static_handler)
        .with_state(state)
        .layer(middleware::from_fn(allow_local_or_tailnet));

    let addr = format!("0.0.0.0:{}", cli.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("git-tree-view listening on {addr} (root = {}; 仅回环/Tailscale 可访问)", cli.root);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
