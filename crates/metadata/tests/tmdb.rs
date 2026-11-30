//! TMDB matching against canned responses (`tmdb.json`; the live API is
//! never called) and the artwork cache.
//!
//! NOTE: the responses in `tmdb.json` are SYNTHETIC. They follow TMDB's documented v3 search
//! shape but were generated, with made-up ids, not recorded from the live API (no key was
//! available). Someone with a key should re-record them: fetch each
//! `/3/search/{movie,tv}?query=...[&year=...]` the test makes and store the body under the same
//! "movie|<normalized title>|<year or empty>" key.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use flicks_metadata::{ArtworkKind, Details, Episode, Error, Match, Media, Tmdb, cache_artwork, normalize, parse};

/// The canned answer for a search URL, as "movie|<normalized query>|<year or empty>".
fn replay() -> Tmdb {
    let canned: HashMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("tmdb.json")).expect("tmdb.json");
    Tmdb::new("test-key", move |url| {
        let rest = url.strip_prefix("https://api.themoviedb.org/3/search/").ok_or(Error::Http("404".into()))?;
        let (kind, query) = rest.split_once('?').ok_or(Error::Http("404".into()))?;
        let kind = if kind == "movie" { "movie" } else { "tv" };
        let (mut text, mut year) = (String::new(), "");
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("query", v)) => text = decode(v),
                Some(("year" | "first_air_date_year", v)) => year = v,
                _ => {}
            }
        }
        let body = canned.get(&format!("{kind}|{}|{year}", normalize(&text))).ok_or(Error::Http("404".into()))?;
        Ok(serde_json::to_vec(body).expect("json"))
    })
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).expect("hex"));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).expect("utf8")
}

#[test]
fn library_of_200_matches_at_least_95_percent() {
    let tmdb = replay();
    let lines: Vec<&str> = include_str!("library.tsv").lines().collect();
    assert_eq!(lines.len(), 200);
    let mut wrong = Vec::new();
    for line in &lines {
        let c: Vec<&str> = line.split('\t').collect();
        let want: u64 = c[1].parse().expect("id");
        let parsed = parse(c[0]);
        let got = tmdb.find(&parsed).expect("canned response").map(|m| m.id).unwrap_or(0);
        if got != want || (c[2] == "tv") != parsed.is_episode() {
            wrong.push(format!("{} -> {parsed:?}: got {got}, want {want}", c[0]));
        }
    }
    let right = lines.len() - wrong.len();
    println!("{right}/200 matched ({:.1}%)", right as f64 / 2.0);
    for w in &wrong {
        println!("{w}");
    }
    assert!(right * 100 >= lines.len() * 95, "{} of 200 wrong", wrong.len());
}

#[test]
fn a_year_picks_between_same_titled_entries() {
    let tmdb = replay();
    let line = include_str!("library.tsv").lines().find(|l| l.contains("Dune - Part Two")).expect("Dune");
    let m = tmdb.find(&parse(line.split('\t').next().expect("path"))).expect("ok").expect("match");
    assert_eq!((m.media, m.year), (Media::Movie, Some(2024)));
    assert!(m.poster.is_some() && m.backdrop.is_some());
}

#[test]
fn an_unknown_title_matches_nothing() {
    let none = Tmdb::new("k", |_| Ok(br#"{"page":1,"results":[],"total_pages":1,"total_results":0}"#.to_vec()));
    assert_eq!(none.find(&parse("Movies/Home Video (2011)/Home Video (2011).mkv")).expect("ok"), None);
}

#[test]
fn no_key_means_no_client() {
    if std::env::var_os("FLICKS_TMDB_KEY").is_none() {
        assert!(Tmdb::from_env().is_none());
    }
}

#[test]
fn episodes_missing_images_and_failures() {
    for (body, still, title, overview) in [
        (
            r#"{"still_path":"/episode.jpg","name":"Pilot","overview":"It starts."}"#,
            Some("/episode.jpg"),
            Some("Pilot"),
            Some("It starts."),
        ),
        (r#"{"still_path":null,"name":"Pilot","overview":""}"#, None, Some("Pilot"), None),
        (r#"{"still_path":"","name":1}"#, None, None, None),
    ] {
        let tmdb = Tmdb::new("k", move |url| {
            assert_eq!(url, "https://api.themoviedb.org/3/tv/7/season/1/episode/2?api_key=k");
            Ok(body.as_bytes().to_vec())
        });
        let e = tmdb.episode(7, 1, 2).unwrap();
        assert_eq!((e.still.as_deref(), e.title.as_deref(), e.overview.as_deref()), (still, title, overview));
    }
    assert_eq!(Tmdb::new("k", |_| Err(Error::NotFound)).episode(7, 1, 2).unwrap(), Episode::default());
    assert!(Tmdb::new("k", |_| Err(Error::Http("down".into()))).episode(7, 1, 2).is_err());
    assert!(Tmdb::new("k", |_| Ok(b"not json".to_vec())).episode(7, 1, 2).is_err());
}

#[test]
fn details_take_the_synopsis_and_an_english_png_logo() {
    let m = Match {
        id: 9,
        media: Media::Tv,
        title: "Show".into(),
        year: None,
        poster: None,
        backdrop: None,
        details: Details::default(),
        episode: Episode::default(),
    };
    for (logos, want) in [
        (
            r#"[{"file_path":"/en.svg","iso_639_1":"en"},{"file_path":"/none.png","iso_639_1":null},{"file_path":"/en.png","iso_639_1":"en"}]"#,
            Some("/en.png"),
        ),
        (
            r#"[{"file_path":"/en.svg","iso_639_1":"en"},{"file_path":"/fr.png","iso_639_1":"fr"},{"file_path":"/none.png","iso_639_1":null}]"#,
            Some("/none.png"),
        ),
        (r#"[{"file_path":"/en.svg","iso_639_1":"en"},{"file_path":1,"iso_639_1":"en"},{"iso_639_1":null}]"#, None),
        ("[]", None),
        (r#""x""#, None),
    ] {
        let body = format!(r#"{{"overview":"About it.","images":{{"logos":{logos}}}}}"#);
        let tmdb = Tmdb::new("k", move |url| {
            assert_eq!(
                url,
                "https://api.themoviedb.org/3/tv/9?api_key=k&append_to_response=images&include_image_language=en,null"
            );
            Ok(body.clone().into_bytes())
        });
        assert_eq!(
            tmdb.details(&m).unwrap(),
            Details { overview: Some("About it.".into()), logo: want.map(Into::into) }
        );
    }
    let movie = Match { media: Media::Movie, ..m.clone() };
    let tmdb = Tmdb::new("k", |url| {
        assert!(url.starts_with("https://api.themoviedb.org/3/movie/9?"));
        Ok(br#"{"overview":""}"#.to_vec())
    });
    assert_eq!(tmdb.details(&movie).unwrap(), Details::default());
    assert!(Tmdb::new("k", |_| Err(Error::Http("down".into()))).details(&m).is_err());
}

#[test]
fn unusable_responses_are_errors_not_panics() {
    let p = parse("Movies/Inception (2010)/Inception (2010).mkv");
    let m = Match {
        id: 1,
        media: Media::Movie,
        title: "x".into(),
        year: None,
        poster: None,
        backdrop: None,
        details: Details::default(),
        episode: Episode::default(),
    };
    for body in [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"results":"x"}"#,
        r#"{"results":[{"id":"x","title":1}]}"#,
        r#"{"images":[]}"#,
        r#"{"images":{"logos":[null,1,{"file_path":null}]},"overview":[]}"#,
        r#"{"overview":"truncated"#,
    ] {
        let tmdb = Tmdb::new("k", move |_| Ok(body.as_bytes().to_vec()));
        let _ = tmdb.find(&p);
        let _ = tmdb.details(&m);
        let _ = tmdb.episode(1, 1, 1);
    }
    let down = Tmdb::new("k", |_| Err(Error::Http("down".into())));
    assert!(down.find(&p).is_err());
    assert!(down.find(&parse("")).expect("nothing to look up").is_none());
}

/// Not a decodable picture: the cache never decodes, it only keeps the bytes.
fn jpeg() -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0];
    b.extend((0..5000u32).map(|i| (i * 7 % 251) as u8));
    b
}

#[test]
fn artwork_is_downloaded_once_and_stored_as_sent() {
    let fetches = Arc::new(AtomicUsize::new(0));
    let count = fetches.clone();
    let poster = jpeg();
    let tmdb = Tmdb::new("k", move |url| {
        assert_eq!(url, "https://image.tmdb.org/t/p/w342/poster100001.jpg");
        count.fetch_add(1, Ordering::SeqCst);
        Ok(poster.clone())
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let file = cache_artwork(&tmdb, dir.path(), ArtworkKind::Poster, "/poster100001.jpg").expect("cached");
    let again = cache_artwork(&tmdb, dir.path(), ArtworkKind::Poster, "/poster100001.jpg").expect("cached");
    assert_eq!(file, again);
    assert_eq!(fetches.load(Ordering::SeqCst), 1);
    assert_eq!(file.file_name().and_then(|n| n.to_str()), Some("w342-poster100001.jpg"));
    assert_eq!(std::fs::read(&file).expect("read"), jpeg());

    // Large backdrops are cached at w1280, logos as PNG at w500.
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    let tmdb = Tmdb::new("k", move |url| match url {
        "https://image.tmdb.org/t/p/w1280/back1.jpg" => Ok(jpeg()),
        "https://image.tmdb.org/t/p/w500/logo1.png" => Ok(png.clone()),
        _ => Err(Error::Http(format!("unexpected {url}"))),
    });
    let backdrop = cache_artwork(&tmdb, dir.path(), ArtworkKind::LargeBackdrop, "/back1.jpg").expect("backdrop");
    assert_eq!(backdrop.file_name().and_then(|n| n.to_str()), Some("w1280-back1.jpg"));
    let logo = cache_artwork(&tmdb, dir.path(), ArtworkKind::Logo, "/logo1.png").expect("logo");
    assert_eq!(logo.file_name().and_then(|n| n.to_str()), Some("logo-w500-logo1.png"));
    assert!(std::fs::read(&logo).expect("read").starts_with(b"\x89PNG"));
}

#[test]
fn artwork_refuses_bad_paths_and_images() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tmdb = Tmdb::new("k", |_| Ok(b"not a jpeg".to_vec()));
    for bad in ["", "/", "/../x.jpg", "/a/b.jpg", "a.jpg", "/a.png", "/a b.jpg", "/..%2f.jpg"] {
        assert!(cache_artwork(&tmdb, dir.path(), ArtworkKind::Poster, bad).is_err(), "{bad}");
    }
    assert!(cache_artwork(&tmdb, dir.path(), ArtworkKind::Poster, "/ok.jpg").is_err());
    let huge = Tmdb::new("k", |_| Ok(vec![0xFF; 5 << 20]));
    assert!(cache_artwork(&huge, dir.path(), ArtworkKind::Poster, "/ok.jpg").is_err());
    // Logos are PNGs: a JPEG, an SVG path or a JPEG path is refused.
    let jpeg_logo = Tmdb::new("k", |_| Ok(jpeg()));
    for bad in ["/ok.png", "/ok.svg", "/ok.jpg", "/../ok.png", "/.png"] {
        assert!(cache_artwork(&jpeg_logo, dir.path(), ArtworkKind::Logo, bad).is_err(), "{bad}");
    }
    let huge_png = Tmdb::new("k", |_| {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.resize(5 << 20, 0);
        Ok(b)
    });
    assert!(cache_artwork(&huge_png, dir.path(), ArtworkKind::Logo, "/ok.png").is_err());
    assert!(std::fs::read_dir(dir.path()).expect("dir").next().is_none(), "nothing written");
}

#[test]
fn fix_match_search_and_full_episode_by_id() {
    use serde_json::json;
    let tv = json!({"id":42,"name":"New Show","first_air_date":"2020-03-01","media_type":"tv",
        "poster_path":"/p.jpg","backdrop_path":"/b.jpg","overview":"Series","images":{"logos":[{"file_path":"/l.png"}]}});
    let tmdb = Tmdb::new("test", move |url| {
        if url.contains("/search/multi?") {
            assert!(url.ends_with("query=New%20%26%20Old"));
            let mut rows = vec![
                json!({"id":9,"name":"Actor","media_type":"person"}),
                json!({"id":8,"title":"New","media_type":"movie","release_date":"2019-01-01"}),
            ];
            rows.extend(std::iter::repeat_n(tv.clone(), 15));
            Ok(json!({"results":rows}).to_string().into_bytes())
        } else if url.contains("/tv/42/season/3/episode/2?") {
            Ok(json!({"name":"Episode","still_path":"/s.jpg","overview":"Story"}).to_string().into_bytes())
        } else {
            assert!(url.contains("/tv/42?"));
            Ok(tv.to_string().into_bytes())
        }
    });
    let rows = tmdb.search_candidates("New & Old", None, Some(2020)).unwrap();
    assert_eq!(rows.len(), 12);
    assert!(rows.iter().all(|r| r.tmdb_id == 42 && r.media == Media::Tv && r.year == Some(2020)));
    let m = tmdb.fetch_by_id(42, Media::Tv, Some(3), Some(2)).unwrap();
    assert_eq!((m.details.overview.as_deref(), m.details.logo.as_deref()), (Some("Series"), Some("/l.png")));
    assert_eq!(
        m.episode,
        Episode { title: Some("Episode".into()), still: Some("/s.jpg".into()), overview: Some("Story".into()) }
    );
}
