//! Artwork cache: each TMDB image is downloaded once and kept exactly as TMDB sent it (JPEG, or PNG
//! for title logos).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Error, Tmdb};

const IMAGES: &str = "https://image.tmdb.org/t/p";
/// Posters, backdrops and logos at these sizes are well under 1 MiB; refuse anything much bigger.
const MAX_BYTES: usize = 4 << 20;
/// Makes each temp file name unique, so threads caching the same image don't share one.
static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkKind {
    /// 342 px wide.
    Poster,
    /// 780 px wide; also an episode's (or movie's) own image.
    Backdrop,
    /// The same backdrop 1280 px wide, for full-width display.
    LargeBackdrop,
    /// 500 px wide transparent PNG title treatment, cached as `logo-w500-<id>.png`.
    Logo,
}

impl ArtworkKind {
    fn size(self) -> &'static str {
        match self {
            Self::Poster => "w342",
            Self::Backdrop => "w780",
            Self::LargeBackdrop => "w1280",
            Self::Logo => "w500",
        }
    }

    fn prefix(self) -> &'static str {
        if self == Self::Logo { "logo-" } else { "" }
    }

    fn extension(self) -> &'static str {
        if self == Self::Logo { "png" } else { "jpg" }
    }

    fn magic(self) -> &'static [u8] {
        if self == Self::Logo { b"\x89PNG\r\n\x1a\n" } else { &[0xFF, 0xD8, 0xFF] }
    }
}

/// Makes sure `tmdb_path` (a TMDB image path like `/abc123.jpg`, or `/abc123.png` for a logo) is
/// cached in `dir` and returns the file. A cached file is returned without touching the network.
pub fn cache_artwork(tmdb: &Tmdb, dir: &Path, kind: ArtworkKind, tmdb_path: &str) -> Result<PathBuf, Error> {
    let id =
        image_id(tmdb_path, kind.extension()).ok_or_else(|| Error::Image(format!("bad image path {tmdb_path:?}")))?;
    let name = format!("{}{}-{id}", kind.prefix(), kind.size());
    let target = dir.join(format!("{name}.{}", kind.extension()));
    if target.is_file() {
        return Ok(target);
    }
    let image = (tmdb.fetch)(&format!("{IMAGES}/{}{tmdb_path}", kind.size()))?;
    if image.len() > MAX_BYTES || !image.starts_with(kind.magic()) {
        return Err(Error::Image(format!("not a {} of a sane size", kind.extension())));
    }
    std::fs::create_dir_all(dir)?;
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}-{}-{n}.tmp", std::process::id()));
    std::fs::write(&tmp, &image)?;
    std::fs::rename(&tmp, &target)?;
    Ok(target)
}

/// `/abc123.jpg` -> `abc123`. TMDB image names are letters and digits; anything else (a path
/// separator, `..`) is rejected so a response can't make us write outside the cache.
fn image_id<'a>(path: &'a str, extension: &str) -> Option<&'a str> {
    let id = path.strip_prefix('/')?.strip_suffix(extension)?.strip_suffix('.')?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
}
