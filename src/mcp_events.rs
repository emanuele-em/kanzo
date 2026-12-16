//! MCP Events (SEP-3415) on Kanzo's Streamable HTTP endpoint.
//!
//! rmcp 3.12 has typed request enums and no hook for protocol methods it does not
//! know, so the beta `events/*` methods are handled here, in front of it: a small
//! axum middleware answers `events/list` and streams `notifications/events/*`
//! from the board's existing event log. Everything else goes to rmcp untouched.

use std::time::Duration;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tokio_util::sync::CancellationToken;

use crate::home::Home;

const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";
const HEARTBEAT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(500);
const MAX_BODY: usize = 1024 * 1024;
const EVENTS_PER_REPLY: usize = 500;

/// The event types this board can stream. Names are the kinds SQLite triggers write.
const TYPES: [(&str, &str); 7] = [
    ("task.created", "A task was created"),
    ("task.moved", "A task changed column"),
    ("task.updated", "A task's fields changed"),
    ("task.deleted", "A task was deleted"),
    ("comment.added", "A comment was added to a task"),
    ("project.deleted", "A project was deleted"),
    ("blocker.deleted", "A task blocker was removed"),
];

#[derive(Clone)]
pub struct EventsState {
    pub home: Home,
    pub shutdown: CancellationToken,
}

/// Hand `events/*` to this module, pass every other JSON-RPC request to rmcp.
pub async fn intercept(State(state): State<EventsState>, req: Request, next: Next) -> Response {
    if req.method() != Method::POST {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    let bytes: Bytes = match to_bytes(body, MAX_BODY).await {
        Ok(bytes) => bytes,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    let rpc: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return forward(parts, bytes, next).await,
    };
    let id = rpc.get("id").cloned().unwrap_or(Value::Null);
    match rpc.get("method").and_then(Value::as_str) {
        Some("events/list") => rpc_result(id, list_result()),
        Some("events/stream") => {
            let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));
            stream(state, id, params).await
        }
        _ => forward(parts, bytes, next).await,
    }
}

async fn forward(parts: axum::http::request::Parts, bytes: Bytes, next: Next) -> Response {
    next.run(Request::from_parts(parts, Body::from(bytes))).await
}

fn rpc_result(id: Value, result: Value) -> Response {
    let mut res = Response::new(Body::from(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()));
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    res
}

fn list_result() -> Value {
    let events: Vec<Value> = TYPES
        .iter()
        .map(|(name, description)| {
            json!({
                "name": name,
                "description": description,
                "delivery": ["push"],
                "inputSchema": { "type": "object", "properties": {} },
                "payloadSchema": {
                    "type": "object",
                    "properties": {
                        "eventId": { "type": "string" },
                        "name": { "type": "string" },
                        "timestamp": { "type": "string" },
                        "data": { "type": "object" },
                        "cursor": { "type": ["string", "null"] },
                    },
                },
            })
        })
        .collect();
    json!({ "events": events })
}

fn sse(value: &Value) -> String {
    format!("event: message\ndata: {}\n\n", value)
}

fn notification(method: &str, params: Value) -> String {
    sse(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
}

async fn stream(state: EventsState, id: Value, params: Value) -> Response {
    let name = params.get("name").and_then(Value::as_str).unwrap_or(TYPES[0].0).to_string();
    let mut cursor = params.get("cursor").and_then(Value::as_str).map(str::to_string);
    let project = params.get("arguments").and_then(|a| a.get("project")).and_then(Value::as_str).map(str::to_string);
    let (tx, rx) = mpsc::unbounded_channel::<String>();
    let shutdown = state.shutdown;
    let home = state.home;
    let sub = id.clone();

    tokio::spawn(async move {
        // The request itself settles first; the stream then carries the grant and events.
        if tx.send(sse(&json!({ "jsonrpc": "2.0", "id": id, "result": {} }))).is_err() {
            return;
        }
        let active = notification(
            "notifications/events/active",
            json!({
                "_meta": { SUBSCRIPTION_ID: sub },
                "cursor": cursor,
                "heartbeatMs": HEARTBEAT.as_millis() as u64,
            }),
        );
        if tx.send(active).is_err() {
            return;
        }
        let mut heartbeat = Instant::now();
        loop {
            if shutdown.is_cancelled() {
                break;
            }
            // A page is a short indexed read; the shared blocking pool would make a
            // stream wait behind unrelated work on a small host.
            let read = (|| -> crate::store::Result<_> {
                let store = home.store()?;
                let project_id = match project.as_deref() {
                    Some(s) => Some(store.find_project(s)?.id),
                    None => None,
                };
                store.events_after(cursor.as_deref(), project_id, EVENTS_PER_REPLY)
            })();
            match read {
                Ok(page) => {
                    for event in page.events.iter().filter(|e| e.kind == name) {
                        let data = serde_json::to_value(event).unwrap_or_else(|_| json!({}));
                        let message = notification(
                            "notifications/events/event",
                            json!({
                                "_meta": { SUBSCRIPTION_ID: sub },
                                "eventId": event.id.to_string(),
                                "name": name,
                                "timestamp": event.at,
                                "data": data,
                                "cursor": page.last,
                            }),
                        );
                        if tx.send(message).is_err() {
                            return;
                        }
                    }
                    cursor = Some(page.last);
                }
                Err(e) => {
                    let message = notification(
                        "notifications/events/error",
                        json!({
                            "_meta": { SUBSCRIPTION_ID: sub },
                            "error": { "code": -32603, "message": e.to_string() },
                        }),
                    );
                    if tx.send(message).is_err() {
                        return;
                    }
                }
            }
            if heartbeat.elapsed() >= HEARTBEAT {
                let message = notification(
                    "notifications/events/heartbeat",
                    json!({
                        "_meta": { SUBSCRIPTION_ID: sub },
                        "cursor": cursor,
                    }),
                );
                if tx.send(message).is_err() {
                    return;
                }
                heartbeat = Instant::now();
            }
            tokio::select! {
                _ = tokio::time::sleep(POLL) => {}
                _ = shutdown.cancelled() => break,
            }
        }
    });

    let frames = UnboundedReceiverStream::new(rx).map(Ok::<_, std::io::Error>);
    let mut res = Response::new(Body::from_stream(frames));
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_event_types_opencode_filters_on_are_advertised_as_push() {
        let result = list_result();
        let events = result["events"].as_array().expect("an array");
        assert!(events.iter().any(|e| e["name"] == "task.created"));
        assert!(events.iter().all(|e| e["delivery"].as_array().is_some_and(|d| d.iter().any(|m| m == "push"))));
        for event in events {
            assert!(event["payloadSchema"].is_object());
            assert!(event["inputSchema"].is_object());
        }
    }

    #[test]
    fn a_notification_carries_the_request_id_as_its_subscription() {
        let text = notification(
            "notifications/events/active",
            json!({ "_meta": { SUBSCRIPTION_ID: 7 }, "heartbeatMs": 15000, "cursor": null }),
        );
        assert!(text.contains("event: message\n"));
        let data = text.strip_prefix("event: message\ndata: ").unwrap().trim();
        let value: Value = serde_json::from_str(data).unwrap();
        // The key must be the extension's literal name, not the Rust constant's name.
        assert_eq!(value["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], 7);
    }
}
