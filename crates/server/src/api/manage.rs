//! Signed admin edits. Fetch remote metadata before opening the SQLite write transaction.
use std::io;
use std::path::Path;

use flicks_metadata::{ArtworkKind, Match, Media, Parsed, Tmdb, cache_artwork};
use hyper::{Method, StatusCode};
use rusqlite::{Connection, TransactionBehavior, named_params, params};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use super::{decode, folder_id, id, item_json, library_error, visible_item};
use crate::Error;
use crate::server::{Reply, State, error, json, status};

const NO_KEY: &str = "FLICKS_TMDB_KEY is not set on this server";

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Movie,
    Tv,
    Other,
}

impl Kind {
    pub(super) fn inferred(p: &Parsed) -> Self {
        if p.season.is_some() || p.episode.is_some() { Self::Tv } else { Self::Movie }
    }

    fn media(self) -> Option<Media> {
        match self {
            Self::Movie => Some(Media::Movie),
            Self::Tv => Some(Media::Tv),
            Self::Other => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        self.media().map_or("other", Media::as_str)
    }
}

// Absent leaves the column alone; an explicit null clears it.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Default, Deserialize)]
pub(super) struct Fields {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub year: Option<Option<u16>>,
    pub media_type: Option<Kind>,
    #[serde(default, deserialize_with = "nullable")]
    pub season: Option<Option<u16>>,
    #[serde(default, deserialize_with = "nullable")]
    pub episode: Option<Option<u16>>,
    #[serde(default, deserialize_with = "nullable")]
    pub category: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
}

impl Fields {
    pub(super) fn valid(&self) -> bool {
        self.title.as_ref().is_none_or(|s| !s.trim().is_empty())
    }

    pub(super) fn any(&self) -> bool {
        self.title.is_some()
            || self.year.is_some()
            || self.media_type.is_some()
            || self.season.is_some()
            || self.episode.is_some()
            || self.category.is_some()
            || self.tags.is_some()
    }

    pub(super) fn apply_to(&self, p: &mut Parsed) {
        if let Some(t) = &self.title {
            p.title.clone_from(t);
        }
        if let Some(y) = self.year {
            p.year = y;
        }
        if let Some(s) = self.season {
            p.season = s;
        }
        if let Some(e) = self.episode {
            p.episode = e;
            p.episode_end = None;
        }
    }

    pub(super) fn store(&self, conn: &Connection, id: i64, manual: bool) -> Result<(), Error> {
        let tags = self.tags.as_ref().map(|v| json!(v).to_string());
        conn.execute(
            "UPDATE library_files SET
                title=COALESCE(:title,title), tmdb_title=CASE WHEN :title IS NULL THEN tmdb_title END,
                year=CASE WHEN :edit_year THEN :year ELSE year END,
                tmdb_year=CASE WHEN NOT :edit_year THEN tmdb_year END,
                season=CASE WHEN :edit_season THEN :season ELSE season END,
                episode=CASE WHEN :edit_episode THEN :episode ELSE episode END,
                episode_end=CASE WHEN NOT :edit_episode THEN episode_end END,
                media_type=COALESCE(:kind,media_type),
                category=CASE WHEN :edit_category THEN :category ELSE category END,
                tags=COALESCE(:tags,tags), manual_override=:manual WHERE id=:id",
            named_params! {
                ":id": id, ":title": self.title, ":edit_year": self.year.is_some(), ":year": self.year.flatten(),
                ":edit_season": self.season.is_some(), ":season": self.season.flatten(),
                ":edit_episode": self.episode.is_some(), ":episode": self.episode.flatten(),
                ":kind": self.media_type.map(Kind::label), ":edit_category": self.category.is_some(),
                ":category": self.category.as_ref().and_then(Option::as_deref), ":tags": tags, ":manual": manual,
            },
        )?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    #[serde(flatten)]
    fields: Fields,
    #[serde(default, deserialize_with = "nullable")]
    tmdb_id: Option<Option<i64>>,
    #[serde(default, deserialize_with = "nullable")]
    tmdb_media: Option<Option<Kind>>,
    #[serde(default)]
    reset_override: bool,
}

pub(super) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(f).await.map_err(io::Error::other)?
}

pub(crate) async fn route(
    state: &State,
    method: &Method,
    path: &str,
    query: Option<&str>,
    body: &[u8],
) -> Result<Reply, Error> {
    if method == Method::GET && path == "tmdb/search" {
        return search(state, query).await;
    }
    let Some(id) = path.strip_prefix("items/").and_then(id) else { return Ok(status(StatusCode::NOT_FOUND)) };
    match *method {
        Method::PATCH => {
            let Ok(edit) = serde_json::from_slice::<Patch>(body) else { return Ok(status(StatusCode::BAD_REQUEST)) };
            patch(state, id, edit).await
        }
        Method::DELETE => match query {
            None | Some("delete_file=false") => delete(state, id, false).await,
            Some("delete_file=true") => delete(state, id, true).await,
            _ => Ok(status(StatusCode::BAD_REQUEST)),
        },
        _ => Ok(status(StatusCode::NOT_FOUND)),
    }
}

fn tmdb_error(e: flicks_metadata::Error) -> Reply {
    match e {
        flicks_metadata::Error::NotFound => error(StatusCode::NOT_FOUND, "TMDB entry not found"),
        _ => error(StatusCode::BAD_GATEWAY, "TMDB request or artwork download failed"),
    }
}

async fn search(state: &State, query: Option<&str>) -> Result<Reply, Error> {
    let Some(tmdb) = state.tmdb.clone() else { return Ok(error(StatusCode::SERVICE_UNAVAILABLE, NO_KEY)) };
    let (mut q, mut media, mut year) = (None, None, None);
    for pair in query.unwrap_or("").split('&') {
        match pair.split_once('=') {
            Some(("q", s)) => q = decode(s),
            Some(("media", "movie")) => media = Some(Media::Movie),
            Some(("media", "tv")) => media = Some(Media::Tv),
            Some(("media", "all")) => media = None,
            Some(("year", s)) if s.parse::<u16>().is_ok() => year = s.parse().ok(),
            _ => return Ok(status(StatusCode::BAD_REQUEST)),
        }
    }
    let Some(q) = q.filter(|q| !q.trim().is_empty()) else { return Ok(status(StatusCode::BAD_REQUEST)) };
    blocking(move || {
        Ok(match tmdb.search_candidates(&q, media, year) {
            Ok(rows) => json(&json!({"results":rows.into_iter().map(|c| json!({
            "tmdb_id":c.tmdb_id, "media":c.media.as_str(), "title":c.title,"year":c.year,"overview":c.overview,
            "poster_url":c.poster_path.map(|p|format!("https://image.tmdb.org/t/p/w342{p}")),
            "backdrop_url":c.backdrop_path.map(|p|format!("https://image.tmdb.org/t/p/w780{p}"))
        })).collect::<Vec<_>>() })),
            Err(e) => tmdb_error(e),
        })
    })
    .await
}

fn cache(tmdb: &Tmdb, dir: &Path, m: &Match) -> Result<(), flicks_metadata::Error> {
    for (kind, path) in [
        (ArtworkKind::Poster, &m.poster),
        (ArtworkKind::Backdrop, &m.backdrop),
        (ArtworkKind::LargeBackdrop, &m.backdrop),
        (ArtworkKind::Logo, &m.details.logo),
        (ArtworkKind::Backdrop, &m.episode.still),
    ] {
        if let Some(path) = path {
            cache_artwork(tmdb, dir, kind, path)?;
        }
    }
    Ok(())
}

pub(super) fn automatic(
    tmdb: &Tmdb,
    dir: &Path,
    parsed: &Parsed,
    kind: Kind,
) -> Result<Option<Match>, flicks_metadata::Error> {
    let Some(media) = kind.media() else { return Ok(None) };
    let Some(mut m) = tmdb.find_as(parsed, media)? else { return Ok(None) };
    m.details = tmdb.details(&m)?;
    if let (Media::Tv, Some(s), Some(e)) = (media, parsed.season, parsed.episode) {
        m.episode = tmdb.episode(m.id, s, e)?;
    }
    cache(tmdb, dir, &m)?;
    Ok(Some(m))
}

pub(super) fn replace_match(conn: &Connection, id: i64, m: Option<&Match>, tried: bool) -> Result<(), Error> {
    // The scanner guards its writes with manual_override=0. The caller owns a write transaction.
    conn.execute(
        "UPDATE library_files SET manual_override=0, still=CASE WHEN still LIKE 'still-%' THEN still END WHERE id=?1",
        [id],
    )?;
    let still =
        m.and_then(|m| if m.media == Media::Movie { m.backdrop.as_deref() } else { m.episode.still.as_deref() });
    flicks_library::set_match(
        conn,
        id,
        m,
        m.map(|m| &m.details).unwrap_or(&Default::default()),
        m.map(|m| &m.episode).unwrap_or(&Default::default()),
        still,
    )
    .map_err(library_error)?;
    if !tried {
        conn.execute("UPDATE library_files SET matched=0 WHERE id=?1", [id])?;
    }
    Ok(())
}

pub(super) fn item_reply(conn: &Connection, id: i64) -> Result<Reply, Error> {
    let Some(item) = visible_item(conn, id)? else { return Ok(status(StatusCode::NOT_FOUND)) };
    Ok(json(&json!({"item":item_json(&item, folder_id(conn,&item)?)})))
}

async fn patch(state: &State, id: i64, edit: Patch) -> Result<Reply, Error> {
    if !edit.fields.valid() {
        return Ok(status(StatusCode::BAD_REQUEST));
    }
    let Some(before) = state.db.call(move |conn| visible_item(conn, id)).await? else {
        return Ok(status(StatusCode::NOT_FOUND));
    };
    let path = Path::new(&before.path);
    let parsed = flicks_metadata::parse(path.file_name().and_then(|s| s.to_str()).unwrap_or(""));
    let replace;
    let mut tried = false;
    let mut matched = None;
    let tmdb = state.tmdb.clone();
    let art = state.data_dir.join("artwork");
    if edit.reset_override {
        replace = true;
        if let Some(tmdb) = tmdb {
            let p = parsed.clone();
            match blocking(move || Ok(automatic(&tmdb, &art, &p, Kind::inferred(&p)))).await? {
                Ok(m) => {
                    matched = m;
                    tried = true;
                }
                Err(e) => return Ok(tmdb_error(e)),
            }
        }
    } else {
        match (edit.tmdb_id, edit.tmdb_media) {
            (None, None) => {
                if !edit.fields.any() {
                    return Ok(status(StatusCode::BAD_REQUEST));
                }
                replace = edit
                    .fields
                    .media_type
                    .is_some_and(|k| before.tmdb_media.as_deref().is_some_and(|m| m != k.label()));
            }
            (Some(None), None | Some(None)) | (None, Some(None)) => replace = true,
            (Some(Some(key)), Some(Some(kind))) if key > 0 => {
                let Some(media) = kind.media() else { return Ok(status(StatusCode::BAD_REQUEST)) };
                let Some(tmdb) = tmdb else { return Ok(error(StatusCode::SERVICE_UNAVAILABLE, NO_KEY)) };
                let season = edit.fields.season.unwrap_or(before.season);
                let episode = edit.fields.episode.unwrap_or(before.episode);
                let found = blocking(move || {
                    Ok(tmdb.fetch_by_id(key, media, season, episode).and_then(|m| {
                        cache(&tmdb, &art, &m)?;
                        Ok(m)
                    }))
                })
                .await?;
                match found {
                    Ok(m) => matched = Some(m),
                    Err(e) => return Ok(tmdb_error(e)),
                }
                replace = true;
                tried = true;
            }
            _ => return Ok(status(StatusCode::BAD_REQUEST)),
        }
    }
    let reply = state
        .db
        .call(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            match visible_item(&tx, id)? {
                None => return Ok(status(StatusCode::NOT_FOUND)),
                Some(now) if now != before => return Ok(error(StatusCode::CONFLICT, "item changed during edit")),
                _ => {}
            }
            if replace {
                replace_match(&tx, id, matched.as_ref(), tried)?;
            }
            if edit.reset_override {
                tx.execute(
                    "UPDATE library_files SET title=?2, year=?3, season=?4, episode=?5,
                    episode_end=?6, edition=?7, media_type=NULL WHERE id=?1",
                    params![
                        id,
                        parsed.title,
                        parsed.year,
                        parsed.season,
                        parsed.episode,
                        parsed.episode_end,
                        parsed.edition
                    ],
                )?;
            } else if let Some(m) = matched {
                tx.execute("UPDATE library_files SET media_type=?2 WHERE id=?1", params![id, m.media.as_str()])?;
            } else if !replace
                && (edit.fields.episode.is_some_and(|e| e != before.episode)
                    || edit.fields.season.is_some_and(|s| s != before.season))
            {
                tx.execute(
                    "UPDATE library_files SET still=NULL, episode_title=NULL, episode_overview=NULL WHERE id=?1",
                    [id],
                )?;
            }
            edit.fields.store(&tx, id, !edit.reset_override)?;
            let reply = item_reply(&tx, id)?;
            tx.commit()?;
            Ok(reply)
        })
        .await?;
    if reply.status().is_success() {
        super::folders_changed(state);
    }
    Ok(reply)
}

async fn delete(state: &State, id: i64, delete_file: bool) -> Result<Reply, Error> {
    state
        .db
        .call(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let Some(item) = visible_item(&tx, id)? else { return Ok(status(StatusCode::NOT_FOUND)) };
            if delete_file {
                let path = Path::new(&item.path);
                if flicks_library::resolve(Path::new(&item.root), path).as_deref() != Some(path) {
                    return Ok(status(StatusCode::FORBIDDEN));
                }
                super::upload::delete_file(path)?;
            }
            tx.execute("DELETE FROM library_streams WHERE file_id=?1", [id])?;
            tx.execute("DELETE FROM library_files WHERE id=?1", [id])?;
            tx.commit()?;
            Ok(status(StatusCode::NO_CONTENT))
        })
        .await
}
