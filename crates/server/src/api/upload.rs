//! Signed, contiguous file uploads. Only complete, probed media becomes visible to the scanner.
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod dir;
use dir::Dir;
use flicks_metadata::{Parsed, Tmdb};
use hyper::body::Bytes;
use hyper::{Method, StatusCode};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::json;
use tokio::time::Instant;

use super::manage::{Fields, Kind, automatic, blocking, item_reply, replace_match};
use crate::server::{Reply, State, error, json, status};
use crate::{Error, keys};

pub(crate) const UPLOAD_CHUNK_MAX: usize = 4 * 1024 * 1024;
const MAX_SIZE: u64 = 200 * 1024 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(30 * 60);
const MAX_UPLOADS: usize = 8;

type Slot = Arc<Mutex<Option<Upload>>>;
#[derive(Default, Clone)]
pub(crate) struct Uploads(Arc<Mutex<HashMap<String, Slot>>>);

struct Upload {
    request: NewUpload,
    root: String,
    dir: Arc<Dir>,
    part: String,
    file: File,
    parsed: Parsed,
    kind: Kind,
    target: PathBuf,
    received: u64,
    touched: Instant,
}

impl Drop for Upload {
    fn drop(&mut self) {
        if let Err(e) = self.dir.remove(self.part.as_ref())
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("upload cleanup: {e}");
        }
    }
}

/// Sessions are intentionally not resumable across restarts. Reclaim this server's staged
/// files before accepting requests, without touching uploads from servers sharing the root.
pub(super) async fn start(state: &Arc<State>) -> Result<(), Error> {
    let folders = state.db.call(|conn| crate::db::folders(conn)).await?;
    let prefix = format!(".flicks-upload-{}.", keys::encode(&state.public));
    blocking(move || {
        for folder in folders {
            let path = Path::new(&folder.path);
            let (Ok(dir), Ok(entries)) = (Dir::open(path), std::fs::read_dir(path)) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let suffix = name.to_str().and_then(|s| s.strip_prefix(&prefix)).and_then(|s| s.strip_suffix(".part"));
                if suffix.and_then(|s| keys::decode(s, 16)).is_some_and(|token| token.len() == 16)
                    && entry.file_type().is_ok_and(|t| t.is_file())
                    && let Err(error) = dir.remove(&name)
                {
                    eprintln!("abandoned upload cleanup: {error}");
                }
            }
        }
        Ok(())
    })
    .await?;
    start_reaper(state);
    Ok(())
}

fn start_reaper(state: &Arc<State>) {
    let map = Arc::downgrade(&state.uploads.0);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let Some(map) = map.upgrade() else { break };
            if let Err(e) = blocking(move || {
                map.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, slot| {
                    let Ok(mut guard) = slot.try_lock() else { return true };
                    if guard.as_ref().is_some_and(|u| u.touched.elapsed() < IDLE) {
                        return true;
                    }
                    guard.take();
                    false
                });
                Ok(())
            })
            .await
            {
                eprintln!("upload expiration: {e}");
            }
        }
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewUpload {
    folder_id: i64,
    filename: String,
    size: u64,
    #[serde(flatten)]
    fields: Fields,
}

pub(super) fn delete_file(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let dir = Dir::open(parent)?;
    if !dir.file(name, false)?.metadata()?.is_file() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    dir.remove(name)
}

fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}
fn illegal(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

fn valid_name(name: &str) -> bool {
    name.len() <= 255
        && !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name.contains("..")
        && !name.chars().any(illegal)
        && !reserved(name)
        && Path::new(name).extension().and_then(OsStr::to_str).is_some_and(|ext| {
            ["mkv", "mp4", "m4v", "mov", "webm", "ts", "avi"].iter().any(|e| ext.eq_ignore_ascii_case(e))
        })
}

fn destination(request: &NewUpload, parsed: &Parsed, kind: Kind) -> PathBuf {
    let safe = parsed.title.replace(illegal, "_");
    let mut title = String::new();
    for c in safe.trim_matches([' ', '.']).chars() {
        if title.len() + c.len_utf8() > 220 {
            break;
        }
        title.push(c);
    }
    if title.is_empty() {
        title.push_str("Untitled");
    }
    if reserved(&title) {
        title.insert(0, '_');
    }
    let parent = match kind {
        Kind::Tv => {
            let show = Path::new("TV").join(title);
            if let Some(s) = parsed.season { show.join(format!("Season {s:02}")) } else { show }
        }
        Kind::Movie => {
            if let Some(year) = parsed.year {
                title.push_str(&format!(" ({year})"));
            }
            Path::new("Movies").join(title)
        }
        Kind::Other => PathBuf::from("Uploads"),
    };
    parent.join(&request.filename)
}

pub(crate) async fn route(
    state: &State,
    method: &Method,
    path: &str,
    query: Option<&str>,
    body: &Bytes,
) -> Result<Reply, Error> {
    if method == Method::POST && path == "uploads" {
        let Ok(request) = serde_json::from_slice::<NewUpload>(body) else { return Ok(status(StatusCode::BAD_REQUEST)) };
        if !valid_name(&request.filename) || !request.fields.valid() || !(1..=MAX_SIZE).contains(&request.size) {
            return Ok(error(StatusCode::BAD_REQUEST, "invalid filename, size, or metadata"));
        }
        let folder = request.folder_id;
        let root = state
            .db
            .call(move |conn| {
                Ok(conn
                    .query_row("SELECT path FROM folders WHERE id=?1", [folder], |r| r.get::<_, String>(0))
                    .optional()?)
            })
            .await?;
        let Some(root) = root else { return Ok(error(StatusCode::NOT_FOUND, "no such library folder")) };
        let uploads = state.uploads.clone();
        let id = format!("{}.{}", keys::encode(&state.public), keys::encode(&keys::random::<16>()?));
        return blocking(move || create(uploads, root, request, id)).await;
    }
    let Some(path) = path.strip_prefix("uploads/") else { return Ok(status(StatusCode::NOT_FOUND)) };
    let (id, action) = path.split_once('/').map_or((path, None), |(id, action)| (id, Some(action)));
    let slot = state.uploads.0.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned();
    let Some(slot) = slot else { return Ok(status(StatusCode::NOT_FOUND)) };
    let id = id.to_owned();
    let uploads = state.uploads.clone();
    let data_dir = state.data_dir.clone();
    let tmdb = state.tmdb.clone();
    let operation = match (method, action) {
        (&Method::PUT, None) => {
            let Some(offset) = query.and_then(|q| q.strip_prefix("offset=")).and_then(|n| n.parse::<u64>().ok()) else {
                return Ok(error(StatusCode::BAD_REQUEST, "missing or invalid offset"));
            };
            Operation::Append(offset, body.clone())
        }
        (&Method::DELETE, None) => Operation::Cancel,
        (&Method::POST, Some("finish")) => Operation::Finish,
        _ => return Ok(status(StatusCode::NOT_FOUND)),
    };
    let finishing = matches!(operation, Operation::Finish);
    let reply = blocking(move || {
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        let Some(upload) = guard.as_mut() else { return Ok(status(StatusCode::NOT_FOUND)) };
        let (reply, done) = if upload.touched.elapsed() >= IDLE {
            (status(StatusCode::NOT_FOUND), true)
        } else {
            upload.touched = Instant::now();
            match operation {
                Operation::Append(offset, body) => (append(upload, &id, offset, &body)?, false),
                Operation::Cancel => {
                    upload.dir.remove(upload.part.as_ref())?;
                    (status(StatusCode::NO_CONTENT), true)
                }
                Operation::Finish => {
                    let reply = finish(upload, &data_dir, tmdb.as_deref())?;
                    let done = reply.status().is_success();
                    (reply, done)
                }
            }
        };
        if done {
            guard.take();
            drop(guard);
            uploads.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
        Ok(reply)
    })
    .await?;
    if finishing && reply.status().is_success() {
        super::folders_changed(state);
    }
    Ok(reply)
}

enum Operation {
    Append(u64, Bytes),
    Finish,
    Cancel,
}

fn create(uploads: Uploads, root: String, request: NewUpload, id: String) -> Result<Reply, Error> {
    let mut parsed = flicks_metadata::parse(&request.filename);
    request.fields.apply_to(&mut parsed);
    let kind = request.fields.media_type.unwrap_or_else(|| Kind::inferred(&parsed));
    let target = destination(&request, &parsed, kind);
    let mut map = uploads.0.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_UPLOADS {
        return Ok(error(StatusCode::TOO_MANY_REQUESTS, "8 uploads already active"));
    }
    let part = format!(".flicks-upload-{id}.part");
    let dir = match Dir::open(Path::new(&root)) {
        Ok(d) => d,
        Err(_) => return Ok(error(StatusCode::FORBIDDEN, "library root unavailable or symlinked")),
    };
    let file = dir.file(part.as_ref(), true)?;
    let reply = json(
        &json!({"upload_id":id,"chunk_size":UPLOAD_CHUNK_MAX,"target_relpath":target.to_string_lossy().replace('\\',"/"),
        "parsed":{"title":parsed.title,"year":parsed.year,"season":parsed.season,"episode":parsed.episode,"media_type":kind}}),
    );
    map.insert(
        id,
        Arc::new(Mutex::new(Some(Upload {
            request,
            root,
            dir,
            part,
            file,
            parsed,
            kind,
            target,
            received: 0,
            touched: Instant::now(),
        }))),
    );
    Ok(reply)
}

fn append(upload: &mut Upload, id: &str, offset: u64, bytes: &[u8]) -> Result<Reply, Error> {
    if offset != upload.received {
        let mut r = json(&json!({"expected_offset":upload.received}));
        *r.status_mut() = StatusCode::CONFLICT;
        return Ok(r);
    }
    if bytes.is_empty() || bytes.len() as u64 > upload.request.size - offset {
        return Ok(error(StatusCode::BAD_REQUEST, "chunk is empty or exceeds the declared size"));
    }
    // Seek explicitly: a partial OS write followed by a retry replaces the incomplete suffix.
    upload.file.seek(SeekFrom::Start(offset))?;
    upload.file.write_all(bytes)?;
    upload.received += bytes.len() as u64;
    Ok(json(&json!({"upload_id":id,"received":upload.received,"size":upload.request.size})))
}

fn finish(u: &Upload, data: &Path, tmdb: Option<&Tmdb>) -> Result<Reply, Error> {
    if u.received != u.request.size {
        return Ok(error(StatusCode::BAD_REQUEST, "upload is incomplete"));
    }
    let facts = match flicks_library::Probed::read(&u.file, &u.target) {
        Ok(f) => f,
        Err(_) => return Ok(error(StatusCode::BAD_REQUEST, "unrecognized or invalid media")),
    };
    let file_meta = u.file.metadata()?;
    if file_meta.len() != u.received {
        return Ok(error(StatusCode::CONFLICT, "partial file changed"));
    }
    let found = tmdb.and_then(|t| match automatic(t, &data.join("artwork"), &u.parsed, u.kind) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("upload TMDB lookup: {e}");
            None
        }
    });
    // Never hold the shared request DB thread or a SQLite write lock during a probe or network call.
    let mut conn = Connection::open_with_flags(data.join(crate::DB_FILE), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", true)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let active: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM folders WHERE id=?1 AND path=?2)",
        params![u.request.folder_id, u.root],
        |r| r.get(0),
    )?;
    if !active {
        return Ok(error(StatusCode::NOT_FOUND, "library folder was removed"));
    }
    let root = match Dir::open(Path::new(&u.root)) {
        Ok(dir) => dir,
        Err(_) => return Ok(status(StatusCode::FORBIDDEN)),
    };
    if !root.same(&u.dir)? {
        return Ok(status(StatusCode::FORBIDDEN));
    }
    let partial = match root.file(u.part.as_ref(), false) {
        Ok(f) => f,
        Err(_) => return Ok(status(StatusCode::CONFLICT)),
    };
    if !dir::same(&partial, &u.file)? {
        return Ok(status(StatusCode::CONFLICT));
    }
    let parent = u.target.parent().ok_or(Error::BadResponse)?;
    let dir = match root.create_parents(parent) {
        Ok(dir) => dir,
        Err(_) => return Ok(error(StatusCode::FORBIDDEN, "cannot create a plain destination directory")),
    };
    let filename = Path::new(&u.request.filename);
    let stem = filename.file_stem().and_then(OsStr::to_str).ok_or(Error::BadResponse)?;
    let ext = filename.extension().and_then(OsStr::to_str).ok_or(Error::BadResponse)?;
    for count in 1..=10_000 {
        let name = if count == 1 { u.request.filename.clone() } else { format!("{stem} ({count}).{ext}") };
        match root.move_new(u.part.as_ref(), &dir, name.as_ref()) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if dir.symlink(name.as_ref())? {
                    return Ok(status(StatusCode::FORBIDDEN));
                }
                continue;
            }
            Err(e) => return Err(e.into()),
        }
        let store = || -> Result<Reply, Error> {
            let path = Path::new(&u.root).join(parent).join(&name);
            let id =
                facts.insert(&tx, &u.root, &path, file_meta.modified()?, &u.parsed).map_err(super::library_error)?;
            replace_match(&tx, id, found.as_ref().and_then(Option::as_ref), found.is_some())?;
            u.request.fields.store(&tx, id, u.request.fields.any())?;
            let reply = item_reply(&tx, id)?;
            tx.commit()?;
            Ok(reply)
        };
        let result = store();
        if result.is_err() {
            dir.move_new(name.as_ref(), &root, u.part.as_ref())?;
        }
        return result;
    }
    Ok(error(StatusCode::CONFLICT, "too many filename collisions"))
}
