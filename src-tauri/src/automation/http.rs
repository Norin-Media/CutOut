use super::jobs::{Jobs, Status};
use crate::automation_product::{Request, ROUTE};
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Serialize;
use serde_json::json;
use std::io::Write;
use tokio::io::AsyncReadExt;

#[derive(Clone, Serialize, serde::Deserialize)]
pub struct Connection {
    pub url: String,
    pub token: String,
}

async fn authorize(State(key): State<String>, req: axum::extract::Request, next: Next) -> Response {
    if req.headers().contains_key(header::ORIGIN)
        || req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            != Some(key.as_str())
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Valid bearer credentials required."})),
        )
            .into_response();
    }
    next.run(req).await
}
type Failure = (StatusCode, Json<serde_json::Value>);
fn failure(code: StatusCode, message: String) -> Failure {
    (code, Json(json!({"error":message})))
}
async fn start(
    State(jobs): State<Jobs>,
    Json(request): Json<Request>,
) -> Result<(StatusCode, Json<Status>), Failure> {
    jobs.start(request)
        .map(|s| (StatusCode::ACCEPTED, Json(s)))
        .map_err(|e| {
            failure(
                if e == "busy" {
                    StatusCode::CONFLICT
                } else {
                    StatusCode::BAD_REQUEST
                },
                e,
            )
        })
}
async fn status(State(jobs): State<Jobs>, Path(id): Path<String>) -> Result<Json<Status>, Failure> {
    jobs.get(&id, false)
        .map(Json)
        .map_err(|e| failure(StatusCode::NOT_FOUND, e))
}
async fn cancel(State(jobs): State<Jobs>, Path(id): Path<String>) -> Result<Json<Status>, Failure> {
    jobs.get(&id, true)
        .map(Json)
        .map_err(|e| failure(StatusCode::NOT_FOUND, e))
}
pub async fn serve(jobs: Jobs, port: u16) -> Result<(), String> {
    let socket = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|e| e.to_string())?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let connection = Connection {
        url: format!("http://{}", socket.local_addr().map_err(|e| e.to_string())?),
        token,
    };
    let routes = Router::new()
        .route(ROUTE, post(start))
        .route("/v1/jobs/{id}", get(status).delete(cancel))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn_with_state(
            format!("Bearer {}", connection.token),
            authorize,
        ))
        .with_state(jobs.clone());
    println!("{}", serde_json::to_string(&connection).unwrap());
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    axum::serve(socket, routes)
        .with_graceful_shutdown(async move {
            let mut byte = [0u8; 1];
            let _ = tokio::io::stdin().read(&mut byte).await;
            jobs.close();
        })
        .await
        .map_err(|e| e.to_string())
}
