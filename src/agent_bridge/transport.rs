use super::{Call, EXPIRED, Failure, Request, Uuid, Value, capabilities, error, now};
use eframe::egui::Context;
use serde_json::json;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(100);
const REQUEST_LIMIT: u64 = 32 * 1024;

pub(super) struct Host {
    pub calls: mpsc::Receiver<Call>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Host {
    pub fn start(ctx: Context) -> io::Result<Self> {
        let config = rynthv::platform::config_directory().map_err(io::Error::other)?;
        if !config.is_absolute() {
            return Err(io::Error::other("Local config directory required"));
        }
        #[cfg(windows)]
        if !matches!(config.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        {
            return Err(io::Error::other("Local config directory required"));
        }
        fs::create_dir_all(&config)?;
        let root = config.join("agent-bridge");
        private_dir(&root)?;
        let lock_path = root.join("host.lock");
        if lock_path.try_exists()? {
            plain(&lock_path, false)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock()
            .map_err(|_| io::Error::other("Another RynthV window owns the agent bridge"))?;
        for child in ["requests", "responses"] {
            private_dir(&root.join(child))?;
        }
        let session = Uuid::new_v4().to_string();
        let token = Uuid::new_v4().to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let (send, calls) = mpsc::sync_channel(1);
        let descriptor = root.join("host.json");
        let announcement = json!({"protocolVersion":3,"host":"rynthv","sessionId":session,
            "token":token,"capabilities":capabilities::manifest()});
        publish(&descriptor, &announcement)?;
        let cleanup = descriptor.clone();
        let worker = thread::Builder::new()
            .name("agent-bridge".into())
            .spawn(move || {
                let _lock = lock;
                service(&root, &session, &token, &cancel, send, ctx);
                let _ = fs::remove_file(descriptor);
            })
            .inspect_err(|_| {
                let _ = fs::remove_file(cleanup);
            })?;
        Ok(Self {
            calls,
            stop,
            worker: Some(worker),
        })
    }
    pub fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(|w| w.is_finished())
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(w) = self.worker.take() {
            w.thread().unpark();
            let _ = w.join();
        }
    }
}

fn plain(path: &Path, dir: bool) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("Unexpected reparse point"));
        }
    }
    if if dir { !m.is_dir() } else { !m.is_file() } {
        return Err(io::Error::other("Unexpected bridge file type"));
    }
    Ok(m)
}
fn private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    };
    #[cfg(not(unix))]
    let created = fs::create_dir(path);
    match created {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => (),
    }
    plain(path, true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    super::windows::restrict_directory(path)?;
    Ok(())
}
fn publish(path: &Path, value: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    if data.len() > 256 * 1024 {
        return Err(io::Error::other("Bridge response too large"));
    }
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let written = file.write_all(&data);
    drop(file);
    let result = written.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn id_of(path: &Path) -> Option<String> {
    if path.extension()? != "json" {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    let id = Uuid::parse_str(name).ok()?.to_string();
    (name == id).then_some(id)
}
fn read(path: &Path) -> Option<Request> {
    if plain(path, false).ok()?.len() > REQUEST_LIMIT {
        return None;
    }
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(REQUEST_LIMIT + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > REQUEST_LIMIT {
        return None;
    }
    serde_json::from_slice(&data).ok()
}
fn service(
    root: &Path,
    session: &str,
    token: &str,
    stop: &AtomicBool,
    send: mpsc::SyncSender<Call>,
    ctx: Context,
) {
    let requests = root.join("requests");
    let responses = root.join("responses");
    let mut seen = HashMap::<String, u64>::new();
    let mut sweep = None::<Instant>;
    while !stop.load(Ordering::Acquire) {
        if sweep.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            seen.retain(|_, until| *until > now());
            if let Ok(entries) = fs::read_dir(&responses) {
                for path in entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| id_of(p).is_some())
                {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    if plain(&path, false)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age.as_secs() > 120)
                    {
                        let _ = fs::remove_file(path);
                    }
                }
            }
            sweep = Some(Instant::now());
        }
        let Ok(entries) = fs::read_dir(&requests) else {
            break;
        };
        for (path, id) in entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                Some((p.clone(), id_of(&p)?))
            })
            .take(8)
        {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let request = read(&path);
            if fs::remove_file(&path).is_err() {
                continue;
            }
            let Some(q) = request else { continue };
            if q.protocol_version != 3 || q.id != id || q.session_id != session || q.token != token
            {
                continue;
            }
            let out = responses.join(format!("{id}.json"));
            if seen.contains_key(&id) || out.exists() {
                continue;
            }
            let value = if !q.live() {
                error(&id, session, EXPIRED)
            } else if seen.len() >= 2048 {
                error(&id, session, Failure("BUSY", "Too many recent requests"))
            } else {
                seen.insert(id.clone(), now() + 120_000);
                let (tx, rx) = mpsc::sync_channel(1);
                if send
                    .try_send(Call {
                        request: q,
                        reply: tx,
                    })
                    .is_err()
                {
                    return;
                }
                ctx.request_repaint();
                loop {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    match rx.recv_timeout(POLL) {
                        Ok(v) => break v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => ctx.request_repaint(),
                    }
                }
            };
            if publish(&out, &value).is_err() {
                let _ = publish(
                    &out,
                    &error(
                        &id,
                        session,
                        Failure("RESPONSE_LIMIT", "Cannot publish bridge response"),
                    ),
                );
            }
        }
        thread::park_timeout(POLL);
    }
}
