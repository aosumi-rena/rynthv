mod actions;
mod capabilities;
mod transport;
#[cfg(windows)]
mod windows;

use crate::{editor::Editor, synthesis::runtime::Runtime};
use eframe::egui::Context;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    protocol_version: u32,
    id: String,
    session_id: String,
    token: String,
    deadline_epoch_ms: u64,
    kind: String,
    action: String,
    args: Value,
    expected_revision: Option<String>,
    expected_effect: Option<String>,
    target: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Request {
    fn live(&self) -> bool {
        let t = now();
        self.deadline_epoch_ms > t && self.deadline_epoch_ms <= t.saturating_add(60_000)
    }
}

#[derive(Clone, Copy)]
struct Failure(&'static str, &'static str);
const INVALID: Failure = Failure("INVALID_ARGUMENT", "Invalid bridge arguments");
const MISSING: Failure = Failure("NOT_FOUND", "The requested target does not exist");
const EXPIRED: Failure = Failure(
    "DEADLINE_EXCEEDED",
    "Request expired or exceeds the deadline limit",
);
type Result<T> = std::result::Result<T, Failure>;

fn error(id: &str, session: &str, f: Failure) -> Value {
    json!({"protocolVersion":3,"id":id,"sessionId":session,"ok":false,"error":{"code":f.0,"message":f.1}})
}

pub(crate) struct Call {
    request: Request,
    reply: mpsc::SyncSender<Value>,
}
impl Call {
    pub fn answer(self, editor: &mut Editor, synth: &Runtime, busy: bool) {
        let q = &self.request;
        let result = if q.live() {
            actions::dispatch(q, editor, synth, busy)
        } else {
            Err(EXPIRED)
        };
        let answer = match result {
            Ok((value, target)) => {
                let mut r = json!({"protocolVersion":3,"id":q.id,"sessionId":q.session_id,"ok":true,
                    "revision":actions::revision(editor),"result":value});
                if let Some(t) = target {
                    r["target"] = t.into();
                }
                r
            }
            Err(e) => error(&q.id, &q.session_id, e),
        };
        let _ = self.reply.send(answer);
    }
}

#[derive(Default)]
pub(crate) struct Bridge {
    host: Option<transport::Host>,
    attempted: bool,
}
impl Bridge {
    pub fn configure(&mut self, enabled: bool, ctx: &Context) -> std::result::Result<(), String> {
        if !enabled {
            self.host = None;
            self.attempted = false;
        } else if !self.attempted {
            self.attempted = true;
            self.host = Some(
                transport::Host::start(ctx.clone()).map_err(|e| format!("Agent bridge: {e}"))?,
            );
        } else if self.host.as_ref().is_some_and(|h| h.finished()) {
            self.host = None;
            return Err("Agent bridge stopped".into());
        }
        Ok(())
    }
    pub fn next(&self) -> Option<Call> {
        self.host.as_ref()?.calls.try_recv().ok()
    }
}
