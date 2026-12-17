//! Single household signalling. Keep only one offer in flight, never persist SDP.
//! The long poll delivers work even behind NAT without a listening HTTP port on the laptop.
use axum::{
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode as Code},
    routing::post,
    Json, Router,
};
use serde_json::{json, Value};
use std::{env, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot, Mutex};
type Reply = Result<Json<Value>, Code>;
struct Job {
    offer: Value,
    reply: oneshot::Sender<Value>,
}
struct Hub {
    phone: String,
    laptop: String,
    queue: mpsc::Sender<Job>,
    inbox: Mutex<mpsc::Receiver<Job>>,
    pending: Mutex<Option<(u64, oneshot::Sender<Value>)>>,
}
fn check(headers: &HeaderMap, key: &str) -> Result<(), Code> {
    if headers.get("authorization").and_then(|v| v.to_str().ok())
        != Some(format!("Bearer {key}").as_str())
    {
        return Err(Code::UNAUTHORIZED);
    }
    Ok(())
}
async fn offer(State(h): State<Arc<Hub>>, headers: HeaderMap, Json(v): Json<Value>) -> Reply {
    check(&headers, &h.phone)?;
    if v["type"] != "offer" || !v["sdp"].is_string() {
        return Err(Code::BAD_REQUEST);
    }
    let (reply, rx) = oneshot::channel();
    h.queue
        .try_send(Job { offer: v, reply })
        .map_err(|_| Code::CONFLICT)?;
    tokio::time::timeout(Duration::from_secs(12), rx)
        .await
        .map_err(|_| Code::GATEWAY_TIMEOUT)?
        .map(Json)
        .map_err(|_| Code::SERVICE_UNAVAILABLE)
}
/// Discard expired offers so a newly started receiver cannot accept stale work.
async fn poll(State(h): State<Arc<Hub>>, headers: HeaderMap) -> Reply {
    check(&headers, &h.laptop)?;
    let mut inbox = h.inbox.lock().await;
    while let Ok(Some(job)) = tokio::time::timeout(Duration::from_secs(24), inbox.recv()).await {
        if job.reply.is_closed() {
            continue;
        }
        let id = rand::random::<u32>() as u64;
        *h.pending.lock().await = Some((id, job.reply));
        return Ok(Json(json!({"id":id,"offer":job.offer})));
    }
    Ok(Json(Value::Null))
}
async fn answer(State(h): State<Arc<Hub>>, headers: HeaderMap, Json(v): Json<Value>) -> Reply {
    check(&headers, &h.laptop)?;
    let mut p = h.pending.lock().await;
    if p.as_ref()
        .is_some_and(|(id, _)| Some(*id) == v["id"].as_u64())
    {
        let (_, tx) = p.take().unwrap();
        tx.send(v["answer"].clone()).map_err(|_| Code::GONE)?;
        return Ok(Json(Value::Null));
    }
    Err(Code::NOT_FOUND)
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (queue, inbox) = mpsc::channel(1);
    let phone = env::var("PHONE")?;
    let laptop = env::var("LAPTOP")?;
    anyhow::ensure!(phone.len() >= 24 && laptop.len() >= 24 && phone != laptop);
    let hub = Arc::new(Hub {
        phone,
        laptop,
        queue,
        inbox: Mutex::new(inbox),
        pending: Mutex::new(None),
    });
    let app = Router::new()
        .route("/offer", post(offer))
        .route("/poll", post(poll))
        .route("/answer", post(answer))
        .layer(DefaultBodyLimit::max(32768))
        .with_state(hub);
    axum::serve(
        tokio::net::TcpListener::bind(("127.0.0.1", env::var("PORT")?.parse::<u16>()?)).await?,
        app,
    )
    .await?;
    Ok(())
}
